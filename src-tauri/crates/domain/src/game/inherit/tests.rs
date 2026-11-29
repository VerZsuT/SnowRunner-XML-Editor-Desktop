//! Тесты модуля `inherit`: цепочка `_parent`, слияние и шаблоны.

use super::*;
use crate::game::templates::Templates;
use crate::xml::{XmlDocument, parse, resolve};

/// Документ предка из §5.7 документации.
const PARENT: &str = "<Truck>\r\n\
	<PhysicsModel Mesh=\"trucks/parent\">\r\n\
	\t<Body Mass=\"10\">\r\n\
	\t\t<Body Mass=\"1\"><Constraint Type=\"Fixed\" /></Body>\r\n\
	\t\t<Body Mass=\"2\"><Constraint Type=\"Prismatic\" /></Body>\r\n\
	\t</Body>\r\n\
	</PhysicsModel>\r\n\
</Truck>\r\n";

/// Документ-ребёнок, наследующий предка.
const CHILD: &str = "<_parent File=\"parent\" />\r\n\
	<Truck>\r\n\
	\t<PhysicsModel Mesh=\"trucks/child\" />\r\n\
	</Truck>\r\n";

/// Загрузчик предка `parent`.
fn load_parent(name: &str) -> Option<Vec<u8>> {
	(name == "parent").then(|| PARENT.as_bytes().to_vec())
}

/// Эффективный вид одного документа без предка: реальное дерево и шаблоны.
fn view(source: &str) -> XmlDocument {
	let mut document = parse(source).unwrap();
	let templates = Templates::from_document(&document, &mut |_| None);

	if let Some(templates) = templates.as_ref() {
		expand_templates(&mut document, templates);
	}

	document
}

#[test]
fn сливает_предка_по_родительскому_файлу() {
	let document = parse(CHILD).unwrap();
	let chain = chain(&document, &mut |name| load_parent(name));

	assert_eq!(chain.len(), 2);

	let view = merge_all(&chain).unwrap();
	let truck = view.element("Truck").unwrap();
	let model = truck.child("PhysicsModel").unwrap();

	assert_eq!(model.attr_value("Mesh").as_deref(), Some("trucks/child"));

	let body = model.child("Body").unwrap();

	assert_eq!(body.attr_value("Mass").as_deref(), Some("10"));
	assert_eq!(body.children_named("Body").count(), 2);
	assert!(view.element("_parent").is_none());
	assert!(view.element("_templates").is_none());
}

#[test]
fn отсутствующий_предок_обрывает_цепочку() {
	let document = parse("<_parent File=\"missing\" />\r\n<Truck />").unwrap();
	let chain = chain(&document, &mut |_| None);

	assert_eq!(chain.len(), 1);
	assert!(merge_all(&chain).unwrap().element("Truck").is_some());
}

#[test]
fn путь_в_имени_предка_игнорируется() {
	let document = parse("<_parent File=\"../secret\" />\r\n<Truck />").unwrap();
	let chain = chain(&document, &mut |_| panic!("файл вне classes не читается"));

	assert_eq!(chain.len(), 1);
}

#[test]
fn взаимные_предки_не_зацикливают_цепочку() {
	let first = parse("<_parent File=\"b\" />\r\n<Root Name=\"a\" />").unwrap();
	let second = parse("<_parent File=\"a\" />\r\n<Root Name=\"b\" />").unwrap();
	let chain = chain(&first, &mut |name| match name {
		"a" => Some(first.to_xml().into_bytes()),
		"b" => Some(second.to_xml().into_bytes()),
		_ => None,
	});

	assert!(chain.len() <= 2, "документов в цепочке: {}", chain.len());
}

#[test]
fn предел_глубины_останавливает_цепочку() {
	let root = parse("<_parent File=\"0\" />\r\n<Root Name=\"root\" />").unwrap();
	let documents: Vec<String> = (0..20)
		.map(|index| {
			format!(
				"<_parent File=\"{}\"/>\r\n<Root Name=\"{index}\"/>",
				index + 1
			)
		})
		.collect();
	let chain = chain(&root, &mut |name| {
		name.parse::<usize>().ok().and_then(|index| {
			documents
				.get(index)
				.map(|source| source.clone().into_bytes())
		})
	});

	assert_eq!(chain.len(), MAX_DEPTH);
}

#[test]
fn сливает_одноимённые_теги_по_индексу() {
	let base = parse(
		"<TruckWheels><TruckRims>\
		<TruckRim Name=\"rim_1\" /><TruckRim Name=\"rim_2\" /><TruckRim Name=\"rim_3\" />\
		<TruckRim Name=\"rim_4\" /><TruckRim Name=\"rim_5\" /></TruckRims></TruckWheels>",
	)
	.unwrap();
	let over = parse(
		"<TruckWheels><TruckRims>\
		<TruckRim Name=\"own_1\" /><TruckRim Name=\"own_2\" />\
		<TruckRim Name=\"own_3\" /><TruckRim Name=\"own_4\" /></TruckRims></TruckWheels>",
	)
	.unwrap();
	let view = merge_one(&base, &over);
	let rims: Vec<String> = view
		.element("TruckWheels")
		.unwrap()
		.child("TruckRims")
		.unwrap()
		.children_named("TruckRim")
		.map(|rim| rim.attr_value("Name").unwrap())
		.collect();

	assert_eq!(rims, ["own_1", "own_2", "own_3", "own_4", "rim_5"]);
}

#[test]
fn удаляет_и_игнорирует_унаследованное() {
	let base =
		parse("<Body Mass=\"10\"><Constraint Type=\"Fixed\" /><Body Mass=\"1\" /></Body>").unwrap();
	let over = parse(
		"<Body><Body _inheritRemove=\"true\" />\
		<Constraint _noinherit=\"true\" ImpactType=\"Truck\" /></Body>",
	)
	.unwrap();
	let view = merge_one(&base, &over);
	let body = view.element("Body").unwrap();

	assert_eq!(body.attr_value("Mass").as_deref(), Some("10"));
	assert_eq!(body.children_named("Body").count(), 0, "тег удалён");
	assert_eq!(body.children_named("Constraint").count(), 1);

	let constraint = body.child("Constraint").unwrap();

	assert_eq!(constraint.attr_value("Type"), None);
	assert_eq!(
		constraint.attr_value("ImpactType").as_deref(),
		Some("Truck")
	);
}

#[test]
fn разворачивает_иерархию_шаблона() {
	let view = view(
		"<_templates>\
		<Body><MyTemplate4 Mass=\"5\">\
		<Constraint Type=\"Fixed\" />\
		<Body Mass=\"1\"><Constraint Type=\"Hinge\" /><Body Mass=\"2\"><Constraint Type=\"Ragdoll\" /></Body></Body>\
		</MyTemplate4></Body>\
		</_templates>\
		<Truck><PhysicsModel Mesh=\"trucks/example_truck\">\
		<Body Mass=\"10\"><Body _template=\"MyTemplate4\"><Body><Body><Constraint AxisLocal=\"(1; 0; 0)\" /></Body></Body></Body></Body>\
		</PhysicsModel></Truck>",
	);
	let model = resolve(&view, "/Truck/PhysicsModel").unwrap();
	let outer = model.child("Body").unwrap();

	assert_eq!(outer.attr_value("Mass").as_deref(), Some("10"));

	let templated = outer.child("Body").unwrap();

	assert_eq!(templated.attr_value("Mass").as_deref(), Some("5"));
	assert_eq!(templated.attr("_template"), None);
	assert_eq!(
		resolve(&view, "/Truck/PhysicsModel/Body/Body/Body")
			.unwrap()
			.attr_value("Mass")
			.as_deref(),
		Some("1")
	);

	let ragged = resolve(&view, "/Truck/PhysicsModel/Body/Body/Body/Body/Constraint").unwrap();

	assert_eq!(ragged.attr_value("AxisLocal").as_deref(), Some("(1; 0; 0)"));
	assert_eq!(ragged.attr_value("Type").as_deref(), Some("Ragdoll"));
}

#[test]
fn элемент_перекрывает_атрибут_шаблона() {
	let view = view(
		"<_templates><Wheel><MyTemplate1 HardpointY=\"0.5\" HardpointZ=\"0.5\" /></Wheel></_templates>\
		<Truck><TruckData><Wheels>\
		<Wheel _template=\"MyTemplate1\" HardpointX=\"1\" HardpointY=\"1\" />\
		</Wheels></TruckData></Truck>",
	);
	let wheel = resolve(&view, "/Truck/TruckData/Wheels/Wheel").unwrap();

	assert_eq!(wheel.attr_value("HardpointX").as_deref(), Some("1"));
	assert_eq!(wheel.attr_value("HardpointY").as_deref(), Some("1"));
	assert_eq!(wheel.attr_value("HardpointZ").as_deref(), Some("0.5"));
	assert_eq!(wheel.attr("_template"), None);
}

#[test]
fn noinherit_отбрасывает_шаблон() {
	let view = view(
		"<_templates><Body><MyTemplate5 Mass=\"5\"><Constraint Type=\"Fixed\" /></MyTemplate5></Body></_templates>\
		<Truck><PhysicsModel><Body _template=\"MyTemplate5\" _noinherit=\"true\" ImpactType=\"Truck\">\
		<Constraint Type=\"Prismatic\" /></Body></PhysicsModel></Truck>",
	);
	let body = resolve(&view, "/Truck/PhysicsModel/Body").unwrap();

	assert_eq!(body.attr_value("Mass"), None);
	assert_eq!(body.attr_value("ImpactType").as_deref(), Some("Truck"));
	assert_eq!(body.children_named("Constraint").count(), 1);
	assert_eq!(
		body.child("Constraint")
			.unwrap()
			.attr_value("Type")
			.as_deref(),
		Some("Prismatic")
	);
	assert_eq!(body.attr("_noinherit"), None);
}

#[test]
fn inherit_remove_убирает_унаследованный_тег() {
	let view = view(
		"<_templates><Body><MyTemplate6 Mass=\"5\">\
		<Constraint Type=\"Fixed\" /><Body Mass=\"1\" />\
		</MyTemplate6></Body></_templates>\
		<Truck><PhysicsModel><Body _template=\"MyTemplate6\"><Body _inheritRemove=\"true\" /></Body></PhysicsModel></Truck>",
	);
	let body = resolve(&view, "/Truck/PhysicsModel/Body").unwrap();

	assert_eq!(body.children_named("Body").count(), 0);
	assert_eq!(body.children_named("Constraint").count(), 1);
}

#[test]
fn отсутствующий_шаблон_оставляет_элемент() {
	let view = view("<Truck><TruckData _template=\"Missing\" FuelCapacity=\"200\" /></Truck>");
	let data = resolve(&view, "/Truck/TruckData").unwrap();

	assert_eq!(data.attr_value("FuelCapacity").as_deref(), Some("200"));
	assert_eq!(data.attr("_template"), Some("Missing"));
}
