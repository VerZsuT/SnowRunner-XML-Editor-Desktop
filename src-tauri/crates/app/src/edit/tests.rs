//! Тесты модуля `edit`: замена реального дерева документа.

use super::*;
use crate::documents::DocumentKind;
use crate::test_support::TestGame;

/// Документ трака с известным полем.
const TRUCK: &str = "<Truck>\r\n\t<TruckData FuelCapacity=\"200\" />\r\n</Truck>\r\n";

/// Открытый документ во временном дереве игры.
fn opened(game: &TestGame) -> Documents {
	game.write("trucks", "truck", TRUCK);

	let mut documents = Documents::new();
	documents
		.open(&game.files(), DocumentKind::Truck, "truck")
		.unwrap();

	documents
}

/// Запрос замены дерева.
fn request<'a>(doc_id: &'a str, xml: &'a str, dry_run: bool) -> ReplaceRequest<'a> {
	ReplaceRequest {
		doc_id,
		xml,
		expect_hash: None,
		dry_run,
	}
}

#[test]
fn replace_tree_заменяет_дерево_и_считает_версию() {
	let game = TestGame::new("edit-replace");
	let mut documents = opened(&game);
	let xml = TRUCK.replace("200", "300");
	let outcome = replace_tree(&mut documents, &request("doc-1", &xml, false)).unwrap();

	assert!(outcome.changed);
	assert_eq!(outcome.info.revision, 1);
	assert!(outcome.info.dirty);
	assert_eq!(
		outcome.written.as_ref().map(|written| written.changed),
		Some(true)
	);
	assert_eq!(
		outcome.parsed_hash(),
		outcome.written.as_ref().unwrap().hash,
		"хеш проверенного дерева — хеш записанного"
	);

	let value = field_value(&documents, "doc-1");

	assert_eq!(value.as_deref(), Some("300"));

	let _ = std::fs::remove_dir_all(&game.root);
}

#[test]
fn replace_tree_dry_run_не_меняет_документ() {
	let game = TestGame::new("edit-dry");
	let mut documents = opened(&game);
	let xml = TRUCK.replace("200", "300");
	let outcome = replace_tree(&mut documents, &request("doc-1", &xml, true)).unwrap();

	assert!(outcome.changed);
	assert!(outcome.written.is_none());
	assert_eq!(outcome.info.revision, 0);
	assert!(!outcome.info.dirty);
	assert_eq!(field_value(&documents, "doc-1").as_deref(), Some("200"));

	let _ = std::fs::remove_dir_all(&game.root);
}

#[test]
fn replace_tree_отклоняет_устаревший_хеш() {
	let game = TestGame::new("edit-stale");
	let mut documents = opened(&game);
	let current = documents.hash("doc-1").unwrap();
	let xml = TRUCK.replace("200", "300");
	let stale = ReplaceRequest {
		expect_hash: Some("00000000"),
		..request("doc-1", &xml, false)
	};
	let error = replace_tree(&mut documents, &stale).unwrap_err();

	match error {
		ReplaceError::StaleHash {
			current: actual,
			expected,
		} => {
			assert_eq!(actual, current);
			assert_eq!(expected, "00000000");
		}
		other => panic!("ожидался StaleHash, получено {other:?}"),
	}

	assert_eq!(field_value(&documents, "doc-1").as_deref(), Some("200"));

	// Верный хеш принимается.
	let accepted = ReplaceRequest {
		expect_hash: Some(&current),
		..request("doc-1", &xml, false)
	};

	assert!(replace_tree(&mut documents, &accepted).unwrap().changed);

	let _ = std::fs::remove_dir_all(&game.root);
}

#[test]
fn replace_tree_отклоняет_смену_корня() {
	let game = TestGame::new("edit-root");
	let mut documents = opened(&game);
	let error = replace_tree(&mut documents, &request("doc-1", "<Trailer />", false)).unwrap_err();

	assert!(
		matches!(error, ReplaceError::RootChanged { .. }),
		"{error:?}"
	);

	let _ = std::fs::remove_dir_all(&game.root);
}

#[test]
fn replace_tree_проверяет_предел_размера() {
	let game = TestGame::new("edit-limit");
	let mut documents = opened(&game);
	let huge = format!("<Truck>{}`</Truck>", " ".repeat(WRITE_TEXT_LIMIT as usize));
	let error = replace_tree(&mut documents, &request("doc-1", &huge, false)).unwrap_err();

	match error {
		ReplaceError::TooLarge { size, limit } => {
			assert!(size > limit);
			assert_eq!(limit, WRITE_TEXT_LIMIT);
		}
		other => panic!("ожидался TooLarge, получено {other:?}"),
	}

	let _ = std::fs::remove_dir_all(&game.root);
}

#[test]
fn replace_tree_идемпотентен() {
	let game = TestGame::new("edit-idempotent");
	let mut documents = opened(&game);
	let outcome = replace_tree(&mut documents, &request("doc-1", TRUCK, false)).unwrap();

	assert!(!outcome.changed);
	assert_eq!(outcome.info.revision, 0);
	assert!(!outcome.info.dirty);
	assert_eq!(
		outcome.written.as_ref().map(|written| written.changed),
		Some(false)
	);

	let _ = std::fs::remove_dir_all(&game.root);
}

#[test]
fn replace_tree_неизвестный_документ_даёт_ошибку() {
	let game = TestGame::new("edit-missing");
	let mut documents = opened(&game);
	let error = replace_tree(&mut documents, &request("doc-404", TRUCK, false)).unwrap_err();

	assert!(
		matches!(error, ReplaceError::Document(DocumentError::NotFound(_))),
		"{error:?}"
	);

	let _ = std::fs::remove_dir_all(&game.root);
}

/// Значение атрибута реального дерева документа.
fn field_value(documents: &Documents, doc_id: &str) -> Option<String> {
	sxmle_domain::xml::resolve(
		documents.get(doc_id).unwrap().document(),
		"/Truck/TruckData",
	)
	.unwrap()
	.attr_value("FuelCapacity")
}
