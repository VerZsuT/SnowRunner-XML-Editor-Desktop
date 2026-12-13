//! Сокеты, колёса и аддоны вне интерфейса (план 14, §4.12).
//!
//! Сценарии для ускорителей MCP: инвентарь сокетов с `ref`, каталог кандидатов,
//! замена двигателя/КПП/подвески/лебёдки, набор колёс, установка и снятие аддона.
//!
//! Все сценарии работают с двумя деревьями: реальным (`document`) и эффективным
//! видом (`view`, слияние `_parent` и раскрытые `_template`). Пишется всегда
//! реальное дерево: унаследованный узел сначала материализуется в нём, а сам
//! сценарий лишь меняет нужные атрибуты — остальные значения продолжают
//! наследоваться. Ошибки — `thiserror` с русскими сообщениями.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use sxmle_domain::game::entities::{Engine, Gearbox, SuspensionSet, TruckAddon, Wheels, Winch};
use sxmle_domain::xml::{Element, Node, XmlDocument, ensure_path, resolve, resolve_mut};
use thiserror::Error;

use crate::actions::{append_name, names, remove_name};
use crate::game::{AddonFile as GameAddonFile, GameFiles, VehicleFile};
use crate::texts::GameTexts;

/// Ошибка сценария сокетов, колёс и аддонов.
///
/// `valid` заполняется там, где агенту нужно подсказать допустимые значения:
/// ближайшие имена файлов, существующие сокеты, типы установки аддонов.
#[derive(Debug, Error)]
pub enum SocketError {
	/// В документе нет элемента Truck.
	#[error("в документе нет элемента Truck")]
	TruckNotFound,

	/// В документе нет элемента GameData.
	#[error("в документе нет элемента GameData")]
	GameDataNotFound,

	/// В документе нет элемента TruckData.
	#[error("в документе нет элемента TruckData")]
	TruckDataNotFound,

	/// Сокет с указанным `ref` не найден.
	#[error("на траке нет сокета {reference}")]
	SocketNotFound {
		/// `ref`, который просили.
		reference: String,
		/// Существующие `ref` сокетов.
		valid: Vec<String>,
	},

	/// `ref` сокета неизвестного вида.
	#[error("неизвестный сокет: {reference}")]
	UnknownSocket {
		/// `ref`, который просили.
		reference: String,
		/// Допустимые `ref` простых сокетов.
		valid: Vec<String>,
	},

	/// Файл-кандидат не существует.
	#[error("файл {folder}/{name}.xml не найден")]
	FileMissing {
		/// Папка классов (`engines`, `wheels`, …).
		folder: &'static str,
		/// Запрошенное имя файла без расширения.
		name: String,
		/// Ближайшие существующие имена.
		valid: Vec<String>,
	},

	/// Нельзя удалить текущий набор колёс.
	#[error("текущий набор колёс {name} удалить нельзя: сначала смените default")]
	DefaultWheelRemoval {
		/// Имя набора колёс.
		name: String,
	},

	/// Унаследованный из `_parent`/`_template` элемент нельзя удалить из файла.
	#[error("элемент {selector} унаследован: уберите его в родительском файле")]
	Inherited {
		/// Путь унаследованного элемента.
		selector: String,
	},

	/// Аддон не найден.
	#[error("аддон не найден: {query}")]
	AddonNotFound {
		/// Запрос.
		query: String,
		/// Ближайшие имена аддонов.
		valid: Vec<String>,
	},

	/// Под имя аддона подходит несколько файлов.
	#[error("под имя аддона подходит несколько файлов: {query}")]
	AddonAmbiguous {
		/// Запрос.
		query: String,
		/// Полные адреса вариантов.
		valid: Vec<String>,
	},

	/// У аддона нет блока `InstallSocket`.
	#[error("аддон {addon} не устанавливается: нет InstallSocket.Type")]
	AddonWithoutSocket {
		/// Имя аддона.
		addon: String,
	},

	/// У трака нет сокетов аддонов.
	#[error("у трака нет сокетов аддонов (аддон {addon})")]
	AddonSocketsMissing {
		/// Имя аддона.
		addon: String,
	},

	/// Трак не найден.
	#[error("трак не найден: {query}")]
	VehicleNotFound {
		/// Запрос.
		query: String,
		/// Ближайшие имена файлов траков.
		valid: Vec<String>,
	},

	/// Под имя трака подходит несколько файлов.
	#[error("под имя трака подходит несколько файлов: {query}")]
	VehicleAmbiguous {
		/// Запрос.
		query: String,
		/// Полные адреса вариантов.
		valid: Vec<String>,
	},

	/// Аргумент неприменим.
	#[error("{0}")]
	InvalidArgument(String),

	/// Ошибка файловой системы.
	#[error("ошибка файловой системы: {0}")]
	Io(String),

	/// Ошибка пути элемента XML.
	#[error("ошибка пути элемента: {0}")]
	Selector(String),
}

impl SocketError {
	/// Допустимые значения для подсказки агенту.
	pub fn valid(&self) -> Option<&[String]> {
		match self {
			Self::SocketNotFound { valid, .. }
			| Self::UnknownSocket { valid, .. }
			| Self::FileMissing { valid, .. }
			| Self::AddonNotFound { valid, .. }
			| Self::AddonAmbiguous { valid, .. }
			| Self::VehicleNotFound { valid, .. }
			| Self::VehicleAmbiguous { valid, .. } => Some(valid),
			_ => None,
		}
	}
}

/// Вид простого сокета трака: `engine`, `gearbox`, `suspension`, `winch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SocketKind {
	/// Двигатели.
	Engine,
	/// Коробки передач.
	Gearbox,
	/// Подвески.
	Suspension,
	/// Лебёдки.
	Winch,
	/// Секция аддонов (только в инвентаре).
	Addon,
}

impl SocketKind {
	/// `ref` сокета в ответах инструментов.
	pub const fn reference(self) -> &'static str {
		match self {
			Self::Engine => "engine",
			Self::Gearbox => "gearbox",
			Self::Suspension => "suspension",
			Self::Winch => "winch",
			Self::Addon => "addon",
		}
	}

	/// Папка классов с файлами-кандидатами.
	pub const fn folder(self) -> Option<&'static str> {
		match self {
			Self::Engine => Some("engines"),
			Self::Gearbox => Some("gearboxes"),
			Self::Suspension => Some("suspensions"),
			Self::Winch => Some("winches"),
			Self::Addon => None,
		}
	}

	/// Путь элемента сокета в дереве трака.
	const fn selector(self) -> Option<&'static str> {
		match self {
			Self::Engine => Some("/Truck/TruckData/EngineSocket"),
			Self::Gearbox => Some("/Truck/TruckData/GearboxSocket"),
			Self::Suspension => Some("/Truck/TruckData/SuspensionSocket"),
			Self::Winch => Some("/Truck/TruckData/WinchUpgradeSocket"),
			Self::Addon => None,
		}
	}

	/// Разбирает `ref` простого сокета.
	pub fn parse(reference: &str) -> Option<Self> {
		match reference {
			"engine" => Some(Self::Engine),
			"gearbox" => Some(Self::Gearbox),
			"suspension" => Some(Self::Suspension),
			"winch" => Some(Self::Winch),
			_ => None,
		}
	}

	/// Все `ref` простых сокетов.
	fn simple_references() -> Vec<String> {
		[Self::Engine, Self::Gearbox, Self::Suspension, Self::Winch]
			.iter()
			.map(|kind| kind.reference().to_owned())
			.collect()
	}
}

/// Сокет трака в инвентаре.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SocketEntry {
	/// Короткий адрес: `engine` или `addonSockets[0].sockets[1]`.
	pub reference: String,
	/// Вид сокета.
	pub kind: SocketKind,
	/// Текущие типы: `Type` простого сокета или `Names` аддонного.
	pub types: Vec<String>,
	/// Значение по умолчанию, если записано.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub default: Option<String>,
	/// Точка крепления аддона, если записана.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub offset: Option<String>,
}

/// Инвентарь сокетов трака: простые сокеты и сокеты аддонов с `ref`.
pub fn inventory(view: &XmlDocument) -> Result<Vec<SocketEntry>, SocketError> {
	let truck = view.element("Truck").ok_or(SocketError::TruckNotFound)?;
	let truck_data = truck.child("TruckData");
	let mut entries = Vec::new();

	for kind in [
		SocketKind::Engine,
		SocketKind::Gearbox,
		SocketKind::Suspension,
		SocketKind::Winch,
	] {
		let Some(name) = simple_element(kind) else {
			continue;
		};
		let Some(socket) = truck_data.and_then(|data| data.child(name)) else {
			continue;
		};

		entries.push(SocketEntry {
			reference: kind.reference().to_owned(),
			kind,
			types: socket.attr_value("Type").into_iter().collect(),
			default: socket.attr_value("Default"),
			offset: None,
		});
	}

	for socket in addon_sockets(view)? {
		entries.push(SocketEntry {
			reference: socket.reference,
			kind: SocketKind::Addon,
			types: names(socket.element, "Names"),
			default: None,
			offset: socket.element.attr_value("Offset"),
		});
	}

	Ok(entries)
}

/// Имя элемента простого сокета.
const fn simple_element(kind: SocketKind) -> Option<&'static str> {
	match kind {
		SocketKind::Engine => Some("EngineSocket"),
		SocketKind::Gearbox => Some("GearboxSocket"),
		SocketKind::Suspension => Some("SuspensionSocket"),
		SocketKind::Winch => Some("WinchUpgradeSocket"),
		SocketKind::Addon => None,
	}
}

/// Результат замены простого сокета.
#[derive(Debug, Clone, PartialEq)]
pub struct SetSocketResult {
	/// `ref` сокета.
	pub reference: String,
	/// Документ изменился.
	pub changed: bool,
	/// Прежний `Type`.
	pub from: Option<String>,
	/// Новый `Type`.
	pub to: String,
	/// Имя записи архива файла-кандидата.
	pub file: Option<String>,
}

/// Меняет `Type` простого сокета с проверкой, что файл-кандидат существует.
///
/// Унаследованный сокет сначала материализуется в реальном дереве: создаётся
/// ветка, и в неё записывается только `Type`, остальные атрибуты продолжают
/// наследоваться от `_parent`/шаблона. Повторный вызов с тем же значением
/// возвращает `changed: false`.
pub fn set_socket(
	document: &mut XmlDocument,
	view: &XmlDocument,
	files: &GameFiles,
	reference: &str,
	value: &str,
) -> Result<SetSocketResult, SocketError> {
	let value = value.trim();

	if value.is_empty() {
		return Err(SocketError::InvalidArgument(
			"пустое имя файла сокета".to_owned(),
		));
	}

	let kind = SocketKind::parse(reference)
		.filter(|kind| *kind != SocketKind::Addon)
		.ok_or_else(|| SocketError::UnknownSocket {
			reference: reference.to_owned(),
			valid: SocketKind::simple_references(),
		})?;
	let folder = kind.folder().unwrap_or("engines");
	let selector = kind.selector().unwrap_or("/Truck/TruckData/EngineSocket");

	let candidate = files
		.resolve(folder, value)
		.ok_or_else(|| SocketError::FileMissing {
			folder,
			name: value.to_owned(),
			valid: nearest(value, module_names(files, folder)),
		})?;

	let socket = resolve(view, selector).map_err(|_| SocketError::SocketNotFound {
		reference: reference.to_owned(),
		valid: inventory_references(view),
	})?;
	let from = socket.attr_value("Type");

	if from.as_deref() == Some(value) {
		return Ok(SetSocketResult {
			reference: reference.to_owned(),
			changed: false,
			from,
			to: value.to_owned(),
			file: Some(files.archive_name(&candidate)),
		});
	}

	if resolve(document, selector).is_err() {
		ensure_path(document, selector).map_err(selector_error)?;
	}

	let socket = resolve_mut(document, selector).map_err(selector_error)?;

	socket.set_attr_value("Type", value);

	Ok(SetSocketResult {
		reference: reference.to_owned(),
		changed: true,
		from,
		to: value.to_owned(),
		file: Some(files.archive_name(&candidate)),
	})
}

/// Допустимые `ref` сокетов документа.
fn inventory_references(view: &XmlDocument) -> Vec<String> {
	inventory(view)
		.map(|entries| entries.into_iter().map(|entry| entry.reference).collect())
		.unwrap_or_default()
}

/// Запись колёс в наборе совместимых.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompatibleWheel {
	/// Имя файла набора колёс.
	pub r#type: String,
	/// Равномерный скейл.
	pub scale: f64,
}

/// Описание колеса для добавления в `<Wheels>`.
///
/// Поля повторяют атрибуты элемента `<Wheel>`: обязателен только `Type`
/// (файл класса из `classes/wheels`). Точную форму элемента автор мода берёт
/// из `read_file` или рецепта гайда; незаданные атрибуты не пишутся.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WheelEntry {
	/// Имя файла колеса (`Type`).
	pub r#type: String,
	/// Положение колеса (`Pos`).
	pub pos: Option<String>,
	/// Правая сторона (`RightSide`).
	pub right_side: Option<bool>,
	/// Переднее или заднее (`Location`).
	pub location: Option<String>,
	/// Крутящий момент (`Torque`).
	pub torque: Option<String>,
	/// Угол поворота (`SteeringAngle`).
	pub steering_angle: Option<f64>,
	/// Наклон колеса (`SteeringCastor`).
	pub steering_castor: Option<f64>,
	/// Минимальная просадка (`SuspensionMin`).
	pub suspension_min: Option<f64>,
	/// Высота подвески (`SuspensionHeight`).
	pub suspension_height: Option<f64>,
	/// Жёсткость подвески (`SuspensionStrength`).
	pub suspension_strength: Option<f64>,
	/// Масса (`Mass`).
	pub mass: Option<f64>,
	/// Радиус (`Radius`).
	pub radius: Option<f64>,
	/// Ширина (`Width`).
	pub width: Option<f64>,
	/// Трение (`Friction`).
	pub friction: Option<f64>,
}

/// Запрос изменения колёс.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WheelsRequest {
	/// Новый `DefaultWheelType`.
	pub default: Option<String>,
	/// Добавить наборы в `CompatibleWheels`.
	pub add: Vec<String>,
	/// Убрать наборы из `CompatibleWheels`.
	pub remove: Vec<String>,
	/// Добавить элемент `<Wheel>`.
	pub entry: Option<WheelEntry>,
}

impl WheelsRequest {
	/// Запрос пуст: ни одного действия.
	pub fn is_empty(&self) -> bool {
		self.default.is_none()
			&& self.add.is_empty()
			&& self.remove.is_empty()
			&& self.entry.is_none()
	}
}

/// Результат изменения колёс.
#[derive(Debug, Clone, PartialEq)]
pub struct WheelsResult {
	/// Документ изменился.
	pub changed: bool,
	/// Текущий `DefaultWheelType`.
	pub default: Option<String>,
	/// Текущий список `CompatibleWheels`.
	pub compatible: Vec<CompatibleWheel>,
}

/// Меняет `DefaultWheelType`, `CompatibleWheels` и `<Wheel>`.
///
/// `default` пишет `Wheels@DefaultWheelType`, `add` добавляет
/// `<CompatibleWheels Type Scale="1"/>` (идемпотентно), `remove` снимает
/// совместимость, `wheelEntry` добавляет элемент `<Wheel>`. Удалить текущий
/// `DefaultWheelType` нельзя — это ошибка `invalidArgument`. Все имена файлов
/// колёс проверяются по `classes/wheels`.
///
/// Списки материализуются целиком: эффективный вид даёт все элементы, включая
/// унаследованные, и реальное дерево получает их явными копиями. Иначе правка
/// списка перепутала бы одноимённые узлы `_parent` при слиянии по индексу.
pub fn set_wheels(
	document: &mut XmlDocument,
	view: &XmlDocument,
	files: &GameFiles,
	request: &WheelsRequest,
) -> Result<WheelsResult, SocketError> {
	if request.is_empty() {
		return Err(SocketError::InvalidArgument(
			"нет ни одного изменения колёс: default, add, remove или wheelEntry".to_owned(),
		));
	}

	let truck = view.element("Truck").ok_or(SocketError::TruckNotFound)?;
	let view_data = truck
		.child("TruckData")
		.ok_or(SocketError::TruckDataNotFound)?;
	let view_wheels = view_data.child("Wheels");

	if let Some(default) = &request.default {
		ensure_candidate(files, "wheels", default)?;
	}

	for name in &request.add {
		ensure_candidate(files, "wheels", name)?;
	}

	if let Some(entry) = &request.entry {
		ensure_candidate(files, "wheels", &entry.r#type)?;
	}

	let current_default = view_wheels.and_then(|wheels| wheels.attr_value("DefaultWheelType"));
	let final_default = request.default.clone().or_else(|| current_default.clone());

	for name in &request.remove {
		if final_default.as_deref() == Some(name.as_str()) {
			return Err(SocketError::DefaultWheelRemoval { name: name.clone() });
		}
	}

	// Элементы копируются целиком: у совместимого набора, кроме `Type` и
	// `Scale`, бывают `OffsetZ`/`RearOffsetZ`, а `Type` чужого мода — ссылка
	// `<файл>/<id>`. Сборка элемента из пары «тип + скейл» записала бы
	// такие колёса неправильно.
	let effective = effective_compatible(view_data);
	let mut elements = effective.clone();

	for name in &request.remove {
		elements.retain(|element| element.attr_value("Type").as_deref() != Some(name.as_str()));
	}

	for name in &request.add {
		if elements
			.iter()
			.any(|element| element.attr_value("Type").as_deref() == Some(name.as_str()))
		{
			continue;
		}

		elements.push(compatible_element(name));
	}

	let mut changed = false;

	if let Some(default) = &request.default
		&& current_default.as_deref() != Some(default.as_str())
	{
		let selector = "/Truck/TruckData/Wheels";

		ensure_path(document, selector).map_err(selector_error)?;
		resolve_mut(document, selector)
			.map_err(selector_error)?
			.set_attr_value("DefaultWheelType", default);
		changed = true;
	}

	if elements != effective {
		// Снять можно только элемент, записанный в файле: унаследованный список
		// перекрывается по индексу, и простое удаление вернуло бы имя родителя.
		for name in &request.remove {
			if effective
				.iter()
				.any(|element| element.attr_value("Type").as_deref() == Some(name.as_str()))
				&& !own_compatible(document, name)
			{
				return Err(SocketError::Inherited {
					selector: format!("/Truck/TruckData/CompatibleWheels[{name}]"),
				});
			}
		}

		replace_children(document, "/Truck/TruckData", "CompatibleWheels", &elements)?;
		changed = true;
	}

	if let Some(entry) = &request.entry {
		let effective_wheels: Vec<Element> = view_wheels
			.map(|wheels| wheels.children_named("Wheel").cloned().collect())
			.unwrap_or_default();
		let duplicate = effective_wheels
			.iter()
			.any(|wheel| same_wheel(wheel, entry));

		if !duplicate {
			let mut elements = effective_wheels;

			elements.push(wheel_element(entry));
			replace_children(document, "/Truck/TruckData/Wheels", "Wheel", &elements)?;
			changed = true;
		}
	}

	Ok(WheelsResult {
		changed,
		default: final_default,
		compatible: elements.iter().map(compatible_wheel).collect(),
	})
}

/// Элементы `CompatibleWheels` эффективного вида как есть.
fn effective_compatible(data: &Element) -> Vec<Element> {
	data.children_named("CompatibleWheels").cloned().collect()
}

/// Пара «тип + скейл» из элемента `CompatibleWheels`.
fn compatible_wheel(element: &Element) -> CompatibleWheel {
	CompatibleWheel {
		r#type: element.attr_value("Type").unwrap_or_default(),
		scale: element
			.attr_value("Scale")
			.and_then(|value| value.trim().parse().ok())
			.unwrap_or(1.0),
	}
}

/// `CompatibleWheels` этого типа записан в реальном дереве (а не унаследован).
fn own_compatible(document: &XmlDocument, name: &str) -> bool {
	resolve(document, "/Truck/TruckData")
		.map(|data| {
			data.children_named("CompatibleWheels")
				.any(|element| element.attr_value("Type").as_deref() == Some(name))
		})
		.unwrap_or(false)
}

/// Новый элемент `<CompatibleWheels>` добавленного набора.
fn compatible_element(name: &str) -> Element {
	let mut element = Element::new("CompatibleWheels");

	element.set_attr_value("Type", name);
	element.set_attr_value("Scale", "1");
	element.self_closing = true;

	element
}

/// Заменяет все дочерние элементы `name` у `parent` явными копиями `items`.
///
/// Удалённые элементы списка не возвращаются из `_parent`: реальное дерево после
/// правки содержит полный эффективный список (минус удалённое, плюс новое), и
/// слияние по индексу даёт ровно его.
fn replace_children(
	document: &mut XmlDocument,
	parent: &str,
	name: &str,
	items: &[Element],
) -> Result<(), SocketError> {
	ensure_path(document, parent).map_err(selector_error)?;

	let real = resolve_mut(document, parent).map_err(selector_error)?;
	let positions: Vec<usize> = real
		.children
		.iter()
		.enumerate()
		.filter_map(|(position, node)| match node {
			Node::Element(element) if element.name == name => Some(position),
			_ => None,
		})
		.collect();
	let insert_at = positions.first().copied().unwrap_or(real.children.len());

	for position in positions.into_iter().rev() {
		real.children.remove(position);
	}

	if !items.is_empty() {
		real.self_closing = false;
	}

	for (offset, item) in items.iter().enumerate() {
		real.children
			.insert(insert_at + offset, Node::Element(item.clone()));
	}

	Ok(())
}

/// Признак того же элемента `<Wheel>`: тип, позиция, сторона и место колеса.
fn same_wheel(existing: &Element, entry: &WheelEntry) -> bool {
	let right_side = entry.right_side.map(bool_text);

	existing.attr_value("Type").as_deref() == Some(entry.r#type.trim())
		&& existing.attr_value("Pos").as_deref() == entry.pos.as_deref()
		&& existing.attr_value("RightSide").as_deref() == right_side
		&& existing.attr_value("Location").as_deref() == entry.location.as_deref()
}

/// Собирает элемент `<Wheel>` по описанию.
fn wheel_element(entry: &WheelEntry) -> Element {
	let mut element = Element::new("Wheel");

	element.set_attr_value("Type", entry.r#type.trim());

	let flags = [
		("Pos", entry.pos.clone()),
		(
			"RightSide",
			entry.right_side.map(|value| bool_text(value).to_owned()),
		),
		("Location", entry.location.clone()),
		("Torque", entry.torque.clone()),
	];
	let floats = [
		("SteeringAngle", entry.steering_angle),
		("SteeringCastor", entry.steering_castor),
		("SuspensionMin", entry.suspension_min),
		("SuspensionHeight", entry.suspension_height),
		("SuspensionStrength", entry.suspension_strength),
		("Mass", entry.mass),
		("Radius", entry.radius),
		("Width", entry.width),
		("Friction", entry.friction),
	];

	for (name, value) in flags {
		if let Some(value) = value {
			element.set_attr_value(name, value);
		}
	}

	for (name, value) in floats {
		if let Some(value) = value {
			element.set_attr_value(name, value.to_string());
		}
	}

	element.self_closing = true;

	element
}

/// Логическое значение атрибута XML.
fn bool_text(value: bool) -> &'static str {
	if value { "true" } else { "false" }
}

/// Результат установки аддона.
#[derive(Debug, Clone, PartialEq)]
pub struct InstallAddonResult {
	/// Документ изменился.
	pub changed: bool,
	/// Тип установки из `InstallSocket.Type`.
	pub install_type: String,
	/// `ref` выбранного сокета.
	pub reference: String,
	/// Текущие `Names` сокета после установки.
	pub names: Vec<String>,
}

/// Устанавливает аддон: тип из `InstallSocket.Type` добавляется в `Names` сокета.
///
/// Сокет не выдумывается: используется существующий сокет трака. Если `socket`
/// задан — он, иначе первый сокет, уже принимающий тип, иначе первый сокет
/// документа (тогда `ref` и `names` в ответе показывают, куда имя попало, и
/// агент может исправить выбор через `write_file`). Унаследованный сокет
/// материализуется вместе с полным списком `Names`, поэтому имена родителя не
/// теряются. Повторная установка — `changed: false`.
pub fn install_addon(
	document: &mut XmlDocument,
	view: &XmlDocument,
	addon: &GameAddonFile,
	socket: Option<&str>,
) -> Result<InstallAddonResult, SocketError> {
	let install_type =
		addon
			.install_type
			.clone()
			.ok_or_else(|| SocketError::AddonWithoutSocket {
				addon: addon.name.clone(),
			})?;
	let sockets = addon_sockets(view)?;

	if sockets.is_empty() {
		return Err(SocketError::AddonSocketsMissing {
			addon: addon.name.clone(),
		});
	}

	let target = match socket {
		Some(reference) => sockets
			.iter()
			.find(|entry| entry.reference == reference)
			.ok_or_else(|| SocketError::SocketNotFound {
				reference: reference.to_owned(),
				valid: sockets
					.iter()
					.map(|entry| entry.reference.clone())
					.collect(),
			})?,
		None => sockets
			.iter()
			.find(|entry| {
				names(entry.element, "Names")
					.iter()
					.any(|name| name == &install_type)
			})
			.unwrap_or(&sockets[0]),
	};
	let current = names(target.element, "Names");

	if current.iter().any(|name| name == &install_type) {
		return Ok(InstallAddonResult {
			changed: false,
			install_type,
			reference: target.reference.clone(),
			names: current,
		});
	}

	prepare_socket(document, view, &target.selector, "Names")?;
	append_name(
		resolve_mut(document, &target.selector).map_err(selector_error)?,
		"Names",
		&install_type,
	);

	let mut result = current;

	result.push(install_type.clone());

	Ok(InstallAddonResult {
		changed: true,
		install_type,
		reference: target.reference.clone(),
		names: result,
	})
}

/// Результат снятия аддона.
#[derive(Debug, Clone, PartialEq)]
pub struct UninstallAddonResult {
	/// Документ изменился.
	pub changed: bool,
	/// Тип установки из `InstallSocket.Type`.
	pub install_type: String,
	/// `ref` сокетов, из которых убрано имя.
	pub removed_from: Vec<String>,
}

/// Снимает аддон: убирает его тип из `Names` всех сокетов трака.
///
/// Дополнительно имя убирается из `NamesBlock` чужих сокетов (снятый аддон
/// больше не должен ничего блокировать). Снятие неустановленного аддона —
/// `changed: false`, `removedFrom: []`.
pub fn uninstall_addon(
	document: &mut XmlDocument,
	view: &XmlDocument,
	addon: &GameAddonFile,
) -> Result<UninstallAddonResult, SocketError> {
	let install_type =
		addon
			.install_type
			.clone()
			.ok_or_else(|| SocketError::AddonWithoutSocket {
				addon: addon.name.clone(),
			})?;
	let sockets = addon_sockets(view)?;
	let mut removed_from = Vec::new();

	for entry in &sockets {
		if !names(entry.element, "Names")
			.iter()
			.any(|name| name == &install_type)
		{
			continue;
		}

		prepare_socket(document, view, &entry.selector, "Names")?;
		remove_name(
			resolve_mut(document, &entry.selector).map_err(selector_error)?,
			"Names",
			&install_type,
		);
		removed_from.push(entry.reference.clone());
	}

	for entry in &sockets {
		if !names(entry.element, "NamesBlock")
			.iter()
			.any(|name| name == &install_type)
		{
			continue;
		}

		prepare_socket(document, view, &entry.selector, "NamesBlock")?;
		remove_name(
			resolve_mut(document, &entry.selector).map_err(selector_error)?,
			"NamesBlock",
			&install_type,
		);
	}

	Ok(UninstallAddonResult {
		changed: !removed_from.is_empty(),
		install_type,
		removed_from,
	})
}

/// Сокет аддона в эффективном виде: `ref`, путь и элемент.
struct AddonSocket<'a> {
	/// Короткий адрес `addonSockets[0].sockets[1]`.
	reference: String,
	/// Путь элемента в документе.
	selector: String,
	/// Элемент `<Socket>`.
	element: &'a Element,
}

/// Сокеты аддонов эффективного вида с `ref`.
fn addon_sockets(view: &XmlDocument) -> Result<Vec<AddonSocket<'_>>, SocketError> {
	let truck = view.element("Truck").ok_or(SocketError::TruckNotFound)?;
	let Some(game_data) = truck.child("GameData") else {
		return Ok(Vec::new());
	};
	let mut result = Vec::new();
	let mut block_index = 0;

	for node in &game_data.children {
		let Node::Element(block) = node else {
			continue;
		};

		if block.name != "AddonSockets" {
			continue;
		}

		let mut socket_index = 0;

		for child in &block.children {
			let Node::Element(socket) = child else {
				continue;
			};

			if socket.name != "Socket" {
				continue;
			}

			result.push(AddonSocket {
				reference: format!("addonSockets[{block_index}].sockets[{socket_index}]"),
				selector: format!(
					"/Truck/GameData/AddonSockets[{block_index}]/Socket[{socket_index}]"
				),
				element: socket,
			});
			socket_index += 1;
		}

		block_index += 1;
	}

	Ok(result)
}

/// Готовит сокет реального дерева к правке атрибута-списка.
///
/// Если узла нет или нужный атрибут наследуется, узел материализуется полной
/// эффективной копией: `append_name`/`remove_name` не должны терять имена
/// родителя.
fn prepare_socket(
	document: &mut XmlDocument,
	view: &XmlDocument,
	selector: &str,
	attribute: &str,
) -> Result<(), SocketError> {
	let effective = resolve(view, selector)
		.map_err(|_| SocketError::SocketNotFound {
			reference: selector.to_owned(),
			valid: Vec::new(),
		})?
		.clone();
	let own = resolve(document, selector)
		.ok()
		.and_then(|element| element.attr_value(attribute));

	if own.is_some() || names(&effective, attribute).is_empty() {
		ensure_path(document, selector).map_err(selector_error)?;

		return Ok(());
	}

	ensure_path(document, selector).map_err(selector_error)?;
	let element = resolve_mut(document, selector).map_err(selector_error)?;

	*element = effective;

	Ok(())
}

/// Проверяет, что файл-кандидат существует в папке классов.
fn ensure_candidate(
	files: &GameFiles,
	folder: &'static str,
	name: &str,
) -> Result<(), SocketError> {
	let name = name.trim();

	if name.is_empty() {
		return Err(SocketError::InvalidArgument(format!(
			"пустое имя файла в {folder}"
		)));
	}

	files
		.resolve(folder, name)
		.map(|_| ())
		.ok_or_else(|| SocketError::FileMissing {
			folder,
			name: name.to_owned(),
			valid: nearest(name, module_names(files, folder)),
		})
}

// ---------------------------------------------------------------------------
// Резолвер имён (§4.18) для write-путей: надёжные уровни без транслитерации.

/// Находит файл трака по имени, названию или уникальным словам запроса.
///
/// Уровни надёжные (write-путь): точное имя без учёта регистра → название
/// целиком → все слова запроса в имени или названии. Несколько совпадений —
/// `VehicleAmbiguous` с адресами, ноль — `VehicleNotFound` с ближайшими именами.
pub fn resolve_vehicle(
	files: &GameFiles,
	texts: &GameTexts,
	query: &str,
	mod_name: Option<&str>,
) -> Result<VehicleFile, SocketError> {
	let query = query.trim();

	if query.is_empty() {
		return Err(SocketError::InvalidArgument("пустое имя трака".to_owned()));
	}

	let all = files
		.vehicle_files(false)
		.map_err(|error| SocketError::Io(error.to_string()))?;
	let filtered: Vec<VehicleFile> = all
		.into_iter()
		.filter(|file| match mod_name {
			Some(mod_name) => file
				.mod_name
				.as_deref()
				.is_some_and(|name| name.eq_ignore_ascii_case(mod_name)),
			None => true,
		})
		.collect();

	let found = match_candidates(&filtered, query, |file| {
		(
			file.name.clone(),
			localized(texts, file.ui_name.as_deref(), file.mod_name.as_deref()),
		)
	});

	match found {
		Candidates::One(index) => Ok(filtered[index].clone()),
		Candidates::Many(indices) => Err(SocketError::VehicleAmbiguous {
			query: query.to_owned(),
			valid: indices
				.into_iter()
				.take(5)
				.map(|index| vehicle_address(&filtered[index]))
				.collect(),
		}),
		Candidates::None => Err(SocketError::VehicleNotFound {
			query: query.to_owned(),
			valid: nearest(
				query,
				filtered
					.iter()
					.map(|file| file.name.clone())
					.collect::<Vec<_>>(),
			),
		}),
	}
}

/// Находит файл аддона трака по имени, названию или уникальным словам запроса.
pub fn resolve_addon(
	files: &GameFiles,
	texts: &GameTexts,
	truck: &str,
	query: &str,
	mod_name: Option<&str>,
) -> Result<GameAddonFile, SocketError> {
	let query = query.trim();

	if query.is_empty() {
		return Err(SocketError::InvalidArgument("пустое имя аддона".to_owned()));
	}

	let all = files
		.addon_files(truck)
		.map_err(|error| SocketError::Io(error.to_string()))?;
	let filtered: Vec<GameAddonFile> = all
		.into_iter()
		.filter(|file| match mod_name {
			Some(mod_name) => file
				.mod_name
				.as_deref()
				.is_some_and(|name| name.eq_ignore_ascii_case(mod_name)),
			None => true,
		})
		.collect();

	let found = match_candidates(&filtered, query, |file| {
		(
			file.name.clone(),
			localized(texts, file.ui_name.as_deref(), file.mod_name.as_deref()),
		)
	});

	match found {
		Candidates::One(index) => Ok(filtered[index].clone()),
		Candidates::Many(indices) => Err(SocketError::AddonAmbiguous {
			query: query.to_owned(),
			valid: indices
				.into_iter()
				.take(5)
				.map(|index| addon_address(&filtered[index]))
				.collect(),
		}),
		Candidates::None => Err(SocketError::AddonNotFound {
			query: query.to_owned(),
			valid: nearest(
				query,
				filtered
					.iter()
					.map(|file| file.name.clone())
					.collect::<Vec<_>>(),
			),
		}),
	}
}

/// Совпадения запроса: один, несколько или ни одного.
enum Candidates {
	/// Индекс единственного совпадения.
	One(usize),
	/// Индексы всех совпадений.
	Many(Vec<usize>),
	/// Совпадений нет.
	None,
}

/// Сопоставляет запрос с именем и названием: имя, название, слова.
fn match_candidates<T>(
	items: &[T],
	query: &str,
	fields: impl Fn(&T) -> (String, Option<String>),
) -> Candidates {
	let query_normalized = normalize(query);

	for level in 0..3 {
		let indices: Vec<usize> = items
			.iter()
			.enumerate()
			.filter(|(_, item)| {
				let (name, title) = fields(*item);
				let name = normalize(&name);
				let title = title.map(|title| normalize(&title)).unwrap_or_default();

				match level {
					0 => name == query_normalized,
					1 => !title.is_empty() && title == query_normalized,
					_ => {
						let tokens = tokenize(&query_normalized);

						!tokens.is_empty()
							&& tokens
								.iter()
								.all(|token| name.contains(token) || title.contains(token))
					}
				}
			})
			.map(|(index, _)| index)
			.collect();

		match indices.len() {
			0 => continue,
			1 => return Candidates::One(indices[0]),
			_ => return Candidates::Many(indices),
		}
	}

	Candidates::None
}

/// Адрес трака для `valid[]`.
fn vehicle_address(file: &VehicleFile) -> String {
	let mut address = file.name.clone();

	if let Some(mod_name) = &file.mod_name {
		address.push_str(&format!(" (mod {mod_name})"));
	} else if let Some(dlc) = &file.dlc {
		address.push_str(&format!(" (dlc {dlc})"));
	}

	address
}

/// Адрес аддона для `valid[]`.
fn addon_address(file: &GameAddonFile) -> String {
	let mut address = file.name.clone();

	if let Some(mod_name) = &file.mod_name {
		address.push_str(&format!(" (mod {mod_name})"));
	} else if let Some(dlc) = &file.dlc {
		address.push_str(&format!(" (dlc {dlc})"));
	}

	address
}

// ---------------------------------------------------------------------------
// Каталог кандидатов (`available`, план 14 §4.12, §8.4).

/// Вид каталога кандидатов.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvailableKind {
	/// Двигатели.
	Engines,
	/// Коробки передач.
	Gearboxes,
	/// Подвески.
	Suspensions,
	/// Лебёдки.
	Winches,
	/// Наборы шин и дисков.
	Wheels,
	/// Аддоны трака.
	Addons,
}

impl AvailableKind {
	/// Разбирает вид каталога из аргумента инструмента.
	pub fn parse(value: &str) -> Option<Self> {
		match value.trim().to_ascii_lowercase().as_str() {
			"engines" | "engine" => Some(Self::Engines),
			"gearboxes" | "gearbox" => Some(Self::Gearboxes),
			"suspensions" | "suspension" => Some(Self::Suspensions),
			"winches" | "winch" => Some(Self::Winches),
			"wheels" | "wheel" => Some(Self::Wheels),
			"addons" | "addon" => Some(Self::Addons),
			_ => None,
		}
	}

	/// Папка классов для кандидатов.
	const fn folder(self) -> Option<&'static str> {
		match self {
			Self::Engines => Some("engines"),
			Self::Gearboxes => Some("gearboxes"),
			Self::Suspensions => Some("suspensions"),
			Self::Winches => Some("winches"),
			Self::Wheels => Some("wheels"),
			Self::Addons => None,
		}
	}

	/// Вид элемента в ответе.
	const fn item_kind(self) -> &'static str {
		match self {
			Self::Engines => "engine",
			Self::Gearboxes => "gearbox",
			Self::Suspensions => "suspension",
			Self::Winches => "winch",
			Self::Wheels => "wheel",
			Self::Addons => "addon",
		}
	}
}

/// Кандидат каталога: имя для записи в сокет или аддон и его характеристики.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AvailableItem {
	/// Вид элемента (`engine`, `gearbox`, …).
	pub kind: String,
	/// Значение для сокета: имя файла классов; у файла чужого мода —
	/// `<файл>/<id>` (у аддона — имя файла аддона).
	pub name: String,
	/// Имя записи архива.
	pub archive_name: String,
	/// Путь файла на диске.
	pub path: String,
	/// Ключ перевода названия.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub ui_name: Option<String>,
	/// Локализованное название.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub ui_name_text: Option<String>,
	/// DLC, из которого взят файл.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub dlc: Option<String>,
	/// Мод, из которого взят файл.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub mod_name: Option<String>,
	/// Крутящий момент (двигатели).
	#[serde(skip_serializing_if = "Option::is_none")]
	pub torque: Option<i64>,
	/// Цена.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub price: Option<i64>,
	/// Радиус колеса (наборы колёс).
	#[serde(skip_serializing_if = "Option::is_none")]
	pub radius: Option<f64>,
	/// Ширина колеса (наборы колёс).
	#[serde(skip_serializing_if = "Option::is_none")]
	pub width: Option<f64>,
	/// Тип установки аддона из `InstallSocket`.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub install_type: Option<String>,
	/// Аддон принимается сокетами трака.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub installed: Option<bool>,
}

/// Каталог кандидатов с характеристиками и локализованными названиями.
///
/// `kind` — вид каталога; `vehicle` нужен только для аддонов (имя файла трака,
/// можно человеческое — находится по точному имени). `query` фильтрует по имени
/// и названию (все слова должны встретиться). Нечитаемые файлы пропускаются,
/// как и в списках игры.
pub fn available(
	files: &GameFiles,
	texts: &GameTexts,
	kind: AvailableKind,
	vehicle: Option<&str>,
	query: Option<&str>,
) -> Vec<AvailableItem> {
	let mut items = if kind == AvailableKind::Addons {
		available_addons(files, texts, vehicle)
	} else {
		available_modules(files, texts, kind)
	};
	let tokens = query.map(tokenize).unwrap_or_default();

	if !tokens.is_empty() {
		items.retain(|item| {
			let name = normalize(&item.name);
			let title = item
				.ui_name_text
				.as_deref()
				.map(normalize)
				.unwrap_or_default();

			tokens
				.iter()
				.all(|token| name.contains(token) || title.contains(token))
		});
	}

	items.sort_by(|left, right| {
		left.name
			.cmp(&right.name)
			.then_with(|| left.path.cmp(&right.path))
	});
	items
}

/// Кандидаты из файлов папки классов: двигатели, КПП, подвески, лебёдки, колёса.
fn available_modules(
	files: &GameFiles,
	texts: &GameTexts,
	kind: AvailableKind,
) -> Vec<AvailableItem> {
	let Some(folder) = kind.folder() else {
		return Vec::new();
	};
	let mut items = Vec::new();

	for path in module_files(files, folder) {
		let Ok(document) = files.read_document(&path) else {
			continue;
		};
		let templates = files.templates(&document);
		let Some(name) = path
			.file_stem()
			.map(|stem| stem.to_string_lossy().into_owned())
		else {
			continue;
		};
		let (dlc, mod_name) = files.source_of(&path);
		let value = module_reference(files, name, mod_name.as_deref());

		// Значение должно разрешаться в этот же файл: у мода без известного
		// идентификатора своего имени нет, а простое имя нашло бы другой файл
		// или не нашлось вовсе — такую ссылку нельзя записать.
		if files.resolve(folder, &value).as_deref() != Some(path.as_path()) {
			continue;
		}

		let mut item = AvailableItem {
			kind: kind.item_kind().to_owned(),
			name: value,
			archive_name: files.archive_name(&path),
			path: path.to_string_lossy().into_owned(),
			ui_name: None,
			ui_name_text: None,
			dlc,
			mod_name: mod_name.clone(),
			torque: None,
			price: None,
			radius: None,
			width: None,
			install_type: None,
			installed: None,
		};

		match kind {
			AvailableKind::Engines => {
				let engines = Engine::list(&document, templates.as_ref());
				let Some(best) = engines
					.iter()
					.max_by_key(|engine| engine.torque.resolved().copied().unwrap_or(0))
				else {
					continue;
				};

				item.ui_name = best
					.game_data
					.as_ref()
					.and_then(|data| data.ui_desc.as_ref())
					.and_then(|desc| desc.ui_name.value.clone());
				item.torque = best.torque.resolved().copied().map(i64::from);
				item.price = best
					.game_data
					.as_ref()
					.and_then(|data| data.price.resolved().copied())
					.map(i64::from);
			}
			AvailableKind::Gearboxes => {
				let gearboxes = Gearbox::list(&document, templates.as_ref());
				let Some(first) = gearboxes.first() else {
					continue;
				};

				item.ui_name = first
					.game_data
					.as_ref()
					.and_then(|data| data.ui_desc.as_ref())
					.and_then(|desc| desc.ui_name.value.clone());
				item.price = first
					.game_data
					.as_ref()
					.and_then(|data| data.price.resolved().copied())
					.map(i64::from);
			}
			AvailableKind::Suspensions => {
				let sets = SuspensionSet::list(&document, templates.as_ref());
				let Some(first) = sets.first() else {
					continue;
				};

				item.ui_name = first
					.game_data
					.as_ref()
					.and_then(|data| data.ui_desc.as_ref())
					.and_then(|desc| desc.ui_name.value.clone());
				item.price = first
					.game_data
					.as_ref()
					.and_then(|data| data.price.resolved().copied())
					.map(i64::from);
			}
			AvailableKind::Winches => {
				let winches = Winch::list(&document, templates.as_ref());
				let Some(first) = winches.first() else {
					continue;
				};

				item.ui_name = first
					.game_data
					.as_ref()
					.and_then(|data| data.ui_desc.as_ref())
					.and_then(|desc| desc.ui_name.value.clone());
				item.price = first
					.game_data
					.as_ref()
					.and_then(|data| data.price.resolved().copied())
					.map(i64::from);
			}
			AvailableKind::Wheels => {
				let Some(wheels) = Wheels::from_document(&document, templates.as_ref()) else {
					continue;
				};

				item.radius = wheels.radius.resolved().copied();
				item.width = wheels.width.resolved().copied();
				item.ui_name = wheels
					.tires
					.first()
					.and_then(|tire| tire.game_data.as_ref())
					.and_then(|data| data.ui_desc.as_ref())
					.and_then(|desc| desc.ui_name.value.clone());
				item.price = wheels
					.tires
					.iter()
					.find_map(|tire| {
						tire.game_data
							.as_ref()
							.and_then(|data| data.price.resolved().copied())
					})
					.map(i64::from);
			}
			AvailableKind::Addons => {}
		}

		item.ui_name_text = localized(texts, item.ui_name.as_deref(), mod_name.as_deref());
		items.push(item);
	}

	items
}

/// Кандидаты-аддоны: каталог аддонов, которые принимает трак.
fn available_addons(
	files: &GameFiles,
	texts: &GameTexts,
	vehicle: Option<&str>,
) -> Vec<AvailableItem> {
	let Some(vehicle) = vehicle.map(str::trim).filter(|value| !value.is_empty()) else {
		return Vec::new();
	};
	let Some(truck) = truck_stem(files, texts, vehicle) else {
		return Vec::new();
	};
	let Ok(addons) = files.addon_files(&truck) else {
		return Vec::new();
	};

	addons
		.into_iter()
		.map(|addon| {
			let ui_name_text =
				localized(texts, addon.ui_name.as_deref(), addon.mod_name.as_deref());
			let price = addon_price(files, &addon.path);

			AvailableItem {
				kind: AvailableKind::Addons.item_kind().to_owned(),
				name: addon.name,
				archive_name: addon.archive_name,
				path: addon.path,
				ui_name: addon.ui_name,
				ui_name_text,
				dlc: addon.dlc,
				mod_name: addon.mod_name,
				torque: None,
				price,
				radius: None,
				width: None,
				install_type: addon.install_type,
				installed: Some(addon.installed),
			}
		})
		.collect()
}

/// Имя файла трака по человеческому запросу: точное имя, затем название.
fn truck_stem(files: &GameFiles, texts: &GameTexts, query: &str) -> Option<String> {
	if files.resolve("trucks", query).is_some() {
		return Some(query.to_owned());
	}

	let normalized = normalize(query);

	files
		.vehicle_files(false)
		.ok()?
		.into_iter()
		.find(|file| {
			normalize(&file.name) == normalized
				|| localized(texts, file.ui_name.as_deref(), file.mod_name.as_deref())
					.map(|title| normalize(&title))
					.is_some_and(|title| title == normalized)
		})
		.map(|file| file.name)
}

/// Цена аддона из его файла.
fn addon_price(files: &GameFiles, path: &str) -> Option<i64> {
	let document = files.read_document(Path::new(path)).ok()?;
	let templates = files.templates(&document);
	let addon = TruckAddon::from_document(&document, templates.as_ref())?;

	addon
		.game_data
		.as_ref()
		.and_then(|data| data.price.resolved().copied())
		.map(i64::from)
}

/// XML-файлы папки классов из игры, DLC и модов.
fn module_files(files: &GameFiles, folder: &str) -> Vec<PathBuf> {
	let mut paths = Vec::new();

	collect_xml(&files.dirs.classes.join(folder), &mut paths);

	for dlc in &files.dlcs {
		collect_xml(
			&files.dirs.dlc.join(dlc).join("classes").join(folder),
			&mut paths,
		);
	}

	for mod_name in read_dirs(&files.dirs.mods) {
		collect_xml(
			&files.dirs.mods.join(&mod_name).join("classes").join(folder),
			&mut paths,
		);
	}

	paths.sort();
	paths.dedup();
	paths
}

/// Имена файлов папки классов без расширения.
fn module_names(files: &GameFiles, folder: &str) -> Vec<String> {
	module_files(files, folder)
		.into_iter()
		.filter_map(|path| {
			path.file_stem()
				.map(|stem| stem.to_string_lossy().into_owned())
		})
		.collect()
}

/// Добавляет XML-файлы каталога (не рекурсивно).
fn collect_xml(dir: &Path, paths: &mut Vec<PathBuf>) {
	let Ok(entries) = fs::read_dir(dir) else {
		return;
	};

	for entry in entries.flatten() {
		let path = entry.path();

		if path.is_file() && path.extension().is_some_and(|extension| extension == "xml") {
			paths.push(path);
		}
	}
}

/// Каталоги внутри каталога, по имени.
fn read_dirs(dir: &Path) -> Vec<String> {
	let Ok(entries) = fs::read_dir(dir) else {
		return Vec::new();
	};

	let mut names: Vec<String> = entries
		.flatten()
		.filter(|entry| entry.path().is_dir())
		.map(|entry| entry.file_name().to_string_lossy().into_owned())
		.collect();

	names.sort();
	names
}

/// Значение ссылки на файл: файл чужого мода адресуется как `<файл>/<id>`.
///
/// Файл активного мода и основной игры пишется простым именем: так его и
/// понимает игра. Мод без известного идентификатора также остаётся простым
/// именем — сослаться на него из другого мода нечем.
fn module_reference(files: &GameFiles, name: String, mod_name: Option<&str>) -> String {
	let Some(mod_name) = mod_name else {
		return name;
	};

	if files.mod_name.as_deref() == Some(mod_name) {
		return name;
	}

	match files.mod_id_of(mod_name) {
		Some(id) => format!("{name}/{id}"),
		None => name,
	}
}

/// Название из переводов: EN → ключ. Мод-файлы ищутся в строках мода.
pub fn localized(texts: &GameTexts, key: Option<&str>, mod_name: Option<&str>) -> Option<String> {
	let key = key?.trim();

	if key.is_empty() {
		return None;
	}

	match texts.get(key, mod_name) {
		Some(text) => Some(text.to_owned()),
		None if key.starts_with("UI_") => None,
		None => Some(key.to_owned()),
	}
}

// ---------------------------------------------------------------------------
// Нормализация и подсказки (§4.18).

/// Нормализация строки: регистр, `_`/`-`, ё и латинско-кириллические гомоглифы.
fn normalize(value: &str) -> String {
	let mut normalized = String::with_capacity(value.len());

	for character in value.chars().flat_map(char::to_lowercase) {
		let character = match character {
			'_' | '-' => ' ',
			'ё' => 'е',
			'а' => 'a',
			'е' => 'e',
			'о' => 'o',
			'р' => 'p',
			'с' => 'c',
			'у' => 'y',
			'х' => 'x',
			'к' => 'k',
			'м' => 'm',
			other => other,
		};

		if character.is_whitespace() {
			if !normalized.ends_with(' ') && !normalized.is_empty() {
				normalized.push(' ');
			}
		} else {
			normalized.push(character);
		}
	}

	normalized.trim_end().to_owned()
}

/// Слова нормализованной строки.
fn tokenize(value: &str) -> Vec<String> {
	normalize(value)
		.split_whitespace()
		.map(str::to_owned)
		.collect()
}

/// Ближайшие имена: расстояние Левенштейна ≤ 2, иначе общий префикс.
fn nearest(query: &str, candidates: Vec<String>) -> Vec<String> {
	let normalized = normalize(query);
	let mut scored: Vec<(usize, String)> = candidates
		.iter()
		.map(|name| (edit_distance(&normalized, &normalize(name)), name.clone()))
		.filter(|(distance, _)| *distance <= 2)
		.collect();

	scored.sort();

	if scored.is_empty() {
		let prefix: String = normalized.chars().take(2).collect();

		if !prefix.is_empty() {
			let mut prefixed: Vec<String> = candidates
				.into_iter()
				.filter(|name| normalize(name).starts_with(&prefix))
				.collect();

			prefixed.sort();
			prefixed.truncate(5);

			return prefixed;
		}
	}

	scored.into_iter().take(5).map(|(_, name)| name).collect()
}

/// Расстояние Левенштейна между строками.
fn edit_distance(left: &str, right: &str) -> usize {
	let right: Vec<char> = right.chars().collect();
	let mut previous: Vec<usize> = (0..=right.len()).collect();

	for (row, left_char) in left.chars().enumerate() {
		let mut current = vec![row + 1];

		for (column, right_char) in right.iter().enumerate() {
			let substitution = previous[column] + usize::from(left_char != *right_char);
			let insert = current[column] + 1;
			let delete = previous[column + 1] + 1;

			current.push(insert.min(delete).min(substitution));
		}

		previous = current;
	}

	previous[right.len()]
}

/// Ошибка пути элемента.
fn selector_error(error: sxmle_domain::xml::SelectorError) -> SocketError {
	SocketError::Selector(error.to_string())
}

#[cfg(test)]
mod tests;
