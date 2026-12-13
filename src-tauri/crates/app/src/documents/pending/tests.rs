//! Тесты очереди несохранённых записей архива.

use super::*;

#[test]
fn pending_entries_добавляются_по_имени_без_учёта_регистра() {
	let mut pending = PendingEntries::new();

	assert!(pending.is_empty());
	assert_eq!(pending.count(), 0);

	let entry = PendingEntry::new(
		"[media]\\classes\\_templates\\trucks.xml",
		b"<_templates />".to_vec(),
		"utf-8",
	);
	let hash = entry.hash.clone();

	pending.add(entry);

	assert_eq!(pending.count(), 1);
	assert!(pending.contains("[MEDIA]\\CLASSES\\_TEMPLATES\\TRUCKS.XML"));
	assert_eq!(
		pending
			.get("[media]\\classes\\_templates\\trucks.xml")
			.unwrap()
			.hash,
		hash
	);
	assert_eq!(
		pending.names(),
		["[media]\\classes\\_templates\\trucks.xml"]
	);

	let taken = pending
		.take("[MEDIA]\\classes\\_templates\\trucks.xml")
		.unwrap();

	assert_eq!(taken.hash, hash);
	assert!(pending.is_empty());

	pending.add(PendingEntry::new("a.xml", b"1".to_vec(), "utf-8"));
	pending.add(PendingEntry::new("b.xml", b"2".to_vec(), "utf-8"));

	assert_eq!(pending.take_all().len(), 2);
	assert!(pending.is_empty());

	pending.add(PendingEntry::new("c.xml", b"3".to_vec(), "utf-8"));
	pending.clear();

	assert_eq!(pending.count(), 0);
}

#[test]
fn документы_хранят_очередь_записей() {
	let mut documents = Documents::new();

	assert!(documents.pending().is_empty());
	documents
		.pending_mut()
		.add(PendingEntry::new("a.xml", b"1".to_vec(), "utf-8"));

	assert_eq!(documents.pending().count(), 1);
	assert!(documents.pending().contains("A.XML"));
}

#[test]
fn запись_с_исходными_байтами_помнит_архив() {
	let entry = PendingEntry::with_original(
		"[media]\\_templates\\trucks.xml",
		b"new".to_vec(),
		"utf-8",
		b"old".to_vec(),
	);

	assert_eq!(entry.bytes, b"new");
	assert_eq!(entry.original.as_deref(), Some(b"old".as_slice()));
	assert_eq!(entry.hash, hash_bytes(b"new"));

	let plain = PendingEntry::new("a.xml", b"1".to_vec(), "utf-8");

	assert_eq!(
		plain.original, None,
		"запись без чтения не восстанавливается"
	);
}
