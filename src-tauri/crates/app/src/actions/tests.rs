//! Тесты модуля `actions`: краны, прицепы и «Банан бандита».

use std::fs;
use std::path::Path;

use super::*;
use sxmle_domain::xml::{FormatPolicy, parse, parse_bytes, resolve};

/// Трак с сокетами кранов, прицепов и аддонов.
const TRUCK: &str = "<Truck><GameData>\
<AddonSockets>\
<Socket Names=\"MinicraneRU\" Offset=\"(0; 0; 0)\" NamesBlock=\"Trailer\">\
<AddonsShift Offset=\"(-1; 0; 0)\" Types=\"MinicraneRU\"/>\
</Socket>\
<Socket Names=\"FrameAddon\" NamesBlock=\"MinicraneRU\"/>\
<Socket Names=\"Trailer\" NamesBlock=\"FrameAddon\"/>\
<Socket Names=\"ScautTrailer\" NamesBlock=\"Trailer\"/>\
</AddonSockets>\
<AddonSockets><Socket Names=\"BigCraneRU\" NamesBlock=\"MinicraneRU\"/></AddonSockets>\
</GameData></Truck>";

/// Документ трака.
fn truck() -> XmlDocument {
	parse(TRUCK).unwrap()
}

/// Имена атрибута у сокета по индексу.
fn socket_names(document: &XmlDocument, index: usize, attribute: &str) -> Vec<String> {
	let selector = format!("/Truck/GameData/AddonSockets[0]/Socket[{index}]");
	let element = resolve(document, &selector).unwrap();

	names(element, attribute)
}

#[test]
fn снимок_действий_читает_сокеты() {
	let document = parse(
		"<Truck><GameData><AddonSockets>\
<Socket Names=\"MinicraneRU\"/>\
<Socket Names=\"ScautTrailer\"/>\
</AddonSockets></GameData></Truck>",
	)
	.unwrap();
	let snapshot = baseline(&document);

	assert_eq!(
		snapshot,
		ActionBaseline {
			crane_ru: true,
			crane_us: false,
			trailer_scout: true,
			trailer_truck: false,
			bandit: false,
		}
	);
}

#[test]
fn добавляет_и_убирает_кран() {
	let mut document = truck();

	assert!(set_crane(&mut document, Crane::Us, true).unwrap());
	assert_eq!(
		socket_names(&document, 0, "Names"),
		["MinicraneRU", "MinicraneUS"]
	);
	assert_eq!(
		socket_names(&document, 1, "NamesBlock"),
		["MinicraneRU", "MinicraneUS"]
	);

	let socket = resolve(&document, "/Truck/GameData/AddonSockets[0]/Socket[0]").unwrap();
	let shifts: Vec<&Element> = socket
		.children
		.iter()
		.filter_map(|node| match node {
			Node::Element(element) if element.name == "AddonsShift" => Some(element),
			_ => None,
		})
		.collect();

	assert_eq!(shifts.len(), 2);
	assert_eq!(
		shifts[0].attr_value("Types").as_deref(),
		Some("MinicraneRU")
	);
	assert_eq!(
		shifts[1].attr_value("Types").as_deref(),
		Some("MinicraneUS")
	);
	assert_eq!(
		shifts[1].attr_value("Offset").as_deref(),
		Some("(-1; 0; 0)")
	);

	assert!(!set_crane(&mut document, Crane::Us, true).unwrap());
	assert!(set_crane(&mut document, Crane::Us, false).unwrap());
	assert_eq!(socket_names(&document, 0, "Names"), ["MinicraneRU"]);
	assert_eq!(socket_names(&document, 1, "NamesBlock"), ["MinicraneRU"]);

	let socket = resolve(&document, "/Truck/GameData/AddonSockets[0]/Socket[0]").unwrap();
	let shifts = socket
		.children
		.iter()
		.filter(|node| matches!(node, Node::Element(element) if element.name == "AddonsShift"))
		.count();

	assert_eq!(shifts, 1);
}

#[test]
fn не_добавляет_кран_без_сокета() {
	let mut document = parse(
		"<Truck><GameData><AddonSockets><Socket Names=\"FrameAddon\"/></AddonSockets></GameData></Truck>",
	)
	.unwrap();

	assert!(matches!(
		set_crane(&mut document, Crane::Ru, true),
		Err(ActionError::SocketNotFound("MinicraneUS"))
	));
}

/// Трак с обычным прицепом, но без прицепа скаута.
const TRAILER_TRUCK: &str = "<Truck><GameData><AddonSockets>\
<Socket Names=\"Trailer\" NamesBlock=\"FrameAddon\"/>\
<Socket Names=\"FrameAddon\" NamesBlock=\"Trailer\">\
<AddonsShift Offset=\"(0; 0; 0)\" Types=\"Trailer\"/>\
</Socket>\
</AddonSockets></GameData></Truck>";

#[test]
fn добавляет_и_убирает_прицеп() {
	let mut document = parse(TRAILER_TRUCK).unwrap();

	assert!(set_trailer(&mut document, Trailer::Scout, true).unwrap());
	assert_eq!(
		socket_names(&document, 0, "Names"),
		["Trailer", "ScautTrailer"]
	);
	assert_eq!(
		socket_names(&document, 1, "NamesBlock"),
		["Trailer", "ScautTrailer"]
	);

	let socket = resolve(&document, "/Truck/GameData/AddonSockets[0]/Socket[1]").unwrap();
	let shifts: Vec<&Element> = socket
		.children
		.iter()
		.filter_map(|node| match node {
			Node::Element(element) if element.name == "AddonsShift" => Some(element),
			_ => None,
		})
		.collect();

	assert_eq!(shifts.len(), 2);
	assert_eq!(shifts[0].attr_value("Types").as_deref(), Some("Trailer"));
	assert_eq!(
		shifts[1].attr_value("Types").as_deref(),
		Some("ScautTrailer")
	);

	assert!(set_trailer(&mut document, Trailer::Scout, false).unwrap());
	assert_eq!(socket_names(&document, 0, "Names"), ["Trailer"]);
	assert_eq!(socket_names(&document, 1, "NamesBlock"), ["Trailer"]);
}

/// Фрагмент ZiKZ 605R: секции прицепов, кадровых аддонов, багажника и стикеров.
const BANDIT: &str = "<Truck><GameData>\
<AddonSockets>\
<Socket Names=\"Trailer\" Offset=\"(-4.823; 0.838; 0)\"/>\
</AddonSockets>\
<AddonSockets>\
<Socket Names=\"ZikzLogLift\" ParentFrame=\"BoneAddonAttachment_cdt\">\
<AddonsShift Offset=\"(-0.35; 0; 0)\" Types=\"zikz605rTrunk\"/>\
</Socket>\
<Socket Names=\"ZikzFrameAddon\" ParentFrame=\"BoneAddonAttachment_cdt\"/>\
<Socket Names=\"ZikzBigCrane\" ParentFrame=\"BoneAddonAttachment_cdt\"/>\
</AddonSockets>\
<AddonSockets>\
<Socket Names=\"zikz605rTrunk\" NamesBlock=\"ZikzBigCrane, ZikzFrameAddon, LargeSemitrailerOiltank\"/>\
</AddonSockets>\
<AddonSockets>\
<Socket InCockpit=\"true\" Names=\"zikz605RSticker_1x1_01\"/>\
</AddonSockets>\
</GameData></Truck>";

/// Файл, правленный 1.4.0: кран в блокировке багажника и сдвиг кадра есть, сокета нет.
const BANDIT_1_4_0: &str = "<Truck><GameData>\
<AddonSockets>\
<Socket Names=\"ZikzFrameAddon\">\
<AddonsShift Offset=\"(-0.5; 0; 0)\" Types=\"CraneKrs58Bandit\"/>\
</Socket>\
<Socket Names=\"zikz605rTrunk\" NamesBlock=\"CraneKrs58Bandit, ZikzBigCrane\"/>\
</AddonSockets></GameData></Truck>";

/// Файл с пустыми секциями от прежних версий.
const BANDIT_EMPTY: &str = "<Truck><GameData>\
<AddonSockets />\
<AddonSockets>\
<Socket Names=\"ZikzFrameAddon\"/>\
<Socket Names=\"zikz605rTrunk\" NamesBlock=\"ZikzBigCrane\"/>\
</AddonSockets>\
<AddonSockets />\
</GameData></Truck>";

/// Частично снятое действие: имя и сдвиг US-крана уже есть, в Names его нет.
const CRANES_PARTIAL: &str = "<Truck><GameData>\
<AddonSockets>\
<Socket Names=\"MinicraneRU\" NamesBlock=\"FrameAddon\">\
<AddonsShift Offset=\"(-1; 0; 0)\" Types=\"MinicraneRU\"/>\
<AddonsShift Offset=\"(-1; 0; 0)\" Types=\"MinicraneUS\"/>\
</Socket>\
<Socket Names=\"FrameAddon\" NamesBlock=\"MinicraneRU, MinicraneUS\"/>\
</AddonSockets></GameData></Truck>";

/// Элемент GameData документа.
fn game_data(document: &XmlDocument) -> &Element {
	document
		.element("Truck")
		.and_then(|truck| truck.child("GameData"))
		.unwrap()
}

/// Секции AddonSockets документа.
fn socket_blocks(document: &XmlDocument) -> Vec<&Element> {
	game_data(document).children_named("AddonSockets").collect()
}

/// Сокет документа по имени в атрибуте Names.
fn socket_by_name<'a>(document: &'a XmlDocument, name: &str) -> &'a Element {
	sockets(game_data(document))
		.into_iter()
		.find(|socket| contains_name(socket, "Names", name))
		.unwrap()
}

/// Сдвиги сокета с типом крана «Банан бандита».
fn bandit_shifts(socket: &Element) -> Vec<&Element> {
	socket
		.children
		.iter()
		.filter_map(|node| match node {
			Node::Element(shift)
				if shift.name == "AddonsShift" && contains_name(shift, "Types", BANDIT_CRANE) =>
			{
				Some(shift)
			}
			_ => None,
		})
		.collect()
}

/// В секции есть сокет.
fn has_socket(block: &Element) -> bool {
	block
		.children
		.iter()
		.any(|child| matches!(child, Node::Element(socket) if socket.name == "Socket"))
}

/// Сокет с указанным именем в документе.
fn has_socket_named(document: &XmlDocument, name: &str) -> bool {
	sockets(game_data(document))
		.iter()
		.any(|socket| contains_name(socket, "Names", name))
}

#[test]
fn добавляет_банан_бандита() {
	let mut document = parse(BANDIT).unwrap();

	assert!(set_bandit_crane(&mut document, true).unwrap());
	assert!(!set_bandit_crane(&mut document, true).unwrap());

	// Секция с краном стоит сразу после секции кадровых аддонов.
	let blocks = socket_blocks(&document);
	assert_eq!(blocks.len(), 5);
	assert!(blocks[2].children.iter().any(|node| matches!(
		node,
		Node::Element(socket)
			if socket.name == "Socket" && contains_name(socket, "Names", BANDIT_CRANE)
	)));

	// Сокет багажника блокирует кран первым именем.
	assert_eq!(
		names(socket_by_name(&document, BANDIT_TRUNK), "NamesBlock"),
		[
			BANDIT_CRANE,
			"ZikzBigCrane",
			"ZikzFrameAddon",
			"LargeSemitrailerOiltank"
		]
	);

	// На кадровом сокете ровно один сдвиг крана с нужным смещением.
	let shifts = bandit_shifts(socket_by_name(&document, BANDIT_FRAME));
	assert_eq!(shifts.len(), 1);
	assert_eq!(
		shifts[0].attr_value("Offset").as_deref(),
		Some(BANDIT_OFFSET)
	);

	// Стикерная секция не тронута.
	assert_eq!(
		names(socket_by_name(&document, "zikz605RSticker_1x1_01"), "Names"),
		["zikz605RSticker_1x1_01"]
	);
}

#[test]
fn снимает_банан_бандита_без_следа() {
	let mut document = parse(BANDIT).unwrap();
	let original = document.to_xml_formatted(&FormatPolicy::default());

	assert!(set_bandit_crane(&mut document, true).unwrap());
	assert!(set_bandit_crane(&mut document, false).unwrap());

	assert_eq!(
		document.to_xml_formatted(&FormatPolicy::default()),
		original
	);
	assert!(socket_blocks(&document).into_iter().all(has_socket));
}

#[test]
fn не_дублирует_банан_бандита_из_1_4_0() {
	let mut document = parse(BANDIT_1_4_0).unwrap();

	assert!(set_bandit_crane(&mut document, true).unwrap());

	let trunk_names = names(socket_by_name(&document, BANDIT_TRUNK), "NamesBlock");
	assert_eq!(
		trunk_names
			.iter()
			.filter(|name| name.as_str() == BANDIT_CRANE)
			.count(),
		1
	);
	assert_eq!(
		bandit_shifts(socket_by_name(&document, BANDIT_FRAME)).len(),
		1
	);
	assert_eq!(
		sockets(game_data(&document))
			.iter()
			.filter(|socket| contains_name(socket, "Names", BANDIT_CRANE))
			.count(),
		1
	);

	assert!(set_bandit_crane(&mut document, false).unwrap());

	assert!(!has_socket_named(&document, BANDIT_CRANE));
	assert_eq!(
		names(socket_by_name(&document, BANDIT_TRUNK), "NamesBlock"),
		["ZikzBigCrane"]
	);
	assert!(bandit_shifts(socket_by_name(&document, BANDIT_FRAME)).is_empty());
	assert!(socket_blocks(&document).into_iter().all(has_socket));
}

#[test]
fn пустая_секция_от_прежней_версии_удаляется() {
	let mut document = parse(BANDIT_EMPTY).unwrap();

	assert!(set_bandit_crane(&mut document, true).unwrap());
	assert!(socket_blocks(&document).into_iter().all(has_socket));

	assert!(set_bandit_crane(&mut document, false).unwrap());
	assert!(socket_blocks(&document).into_iter().all(has_socket));
	assert!(!has_socket_named(&document, BANDIT_CRANE));
}

#[test]
fn не_дублирует_кран_и_сдвиги() {
	let mut document = parse(CRANES_PARTIAL).unwrap();

	assert!(set_crane(&mut document, Crane::Us, true).unwrap());

	let socket = resolve(&document, "/Truck/GameData/AddonSockets[0]/Socket[0]").unwrap();
	let shifts = socket
		.children
		.iter()
		.filter(|node| matches!(node, Node::Element(element) if element.name == "AddonsShift"))
		.count();

	assert_eq!(shifts, 2);
	assert_eq!(names(socket, "Names"), ["MinicraneRU", "MinicraneUS"]);
	assert_eq!(
		socket_names(&document, 1, "NamesBlock"),
		["MinicraneRU", "MinicraneUS"]
	);
}

/// Путь к файлу ZiKZ 605R локальной фикстуры.
fn bandit_fixture() -> std::path::PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR"))
		.join("../../../initialpak/[media]/_dlc/dlc_4/classes/trucks/zikz_605r.xml")
}

#[test]
fn банан_бандита_на_файле_605r_без_следа() {
	let Ok(bytes) = fs::read(bandit_fixture()) else {
		eprintln!("фикстура initialpak/ отсутствует: тест пропущен");

		return;
	};

	let policy = FormatPolicy::default();
	let mut document = parse_bytes(&bytes).expect("файл 605R разбирается");
	let original = document.to_xml_formatted(&policy);

	assert!(set_bandit_crane(&mut document, true).unwrap());

	// Секция крана идёт сразу после секции с ZikzFrameAddon, а не в конце GameData.
	let blocks = socket_blocks(&document);
	let frame = blocks
		.iter()
		.position(|block| {
			block.children.iter().any(|node| {
				matches!(
					node,
					Node::Element(socket)
						if socket.name == "Socket" && contains_name(socket, "Names", BANDIT_FRAME)
				)
			})
		})
		.expect("секция кадровых аддонов");

	assert!(blocks[frame + 1].children.iter().any(|node| matches!(
		node,
		Node::Element(socket)
			if socket.name == "Socket" && contains_name(socket, "Names", BANDIT_CRANE)
	)));
	assert_eq!(
		bandit_shifts(socket_by_name(&document, BANDIT_FRAME)).len(),
		1
	);
	assert_eq!(
		names(socket_by_name(&document, BANDIT_TRUNK), "NamesBlock")
			.first()
			.map(String::as_str),
		Some(BANDIT_CRANE)
	);

	assert!(set_bandit_crane(&mut document, false).unwrap());
	assert_eq!(document.to_xml_formatted(&policy), original);
}
