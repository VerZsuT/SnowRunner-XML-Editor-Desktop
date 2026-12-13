//! Несохранённые записи архива: [`PendingEntries`] живут рядом с документами.

use std::collections::BTreeMap;

use super::Documents;
use super::text::hash_bytes;

impl Documents {
	/// Несохранённые записи архива.
	pub fn pending(&self) -> &PendingEntries {
		&self.pending
	}

	/// Несохранённые записи архива для изменения.
	pub fn pending_mut(&mut self) -> &mut PendingEntries {
		&mut self.pending
	}
}

/// Несохранённая запись архива: файл вне документов редактора (`sxmle_write_entry`).
///
/// Байты хранятся в кодировке записи: пересборка архива берёт их как есть, а
/// агент присылает UTF-8-текст. Хеш — CRC32 байтов, по нему `write_entry`
/// проверяет `expectHash`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingEntry {
	/// Имя записи архива в написании central directory.
	pub archive_name: String,

	/// Байты в кодировке записи.
	pub bytes: Vec<u8>,

	/// Кодировка записи (`utf-8`, `windows-1251`, …).
	pub encoding: String,

	/// CRC32 байтов, восемь шестнадцатеричных цифр.
	pub hash: String,

	/// Байты записи до правки: ими восстанавливается файл в `mainTemp`
	/// при отмене. `None` — запись создана без чтения текущего содержимого
	/// (тесты и служебные вставки): восстанавливать нечего.
	pub original: Option<Vec<u8>>,
}

impl PendingEntry {
	/// Создаёт запись и считает хеш байтов.
	pub fn new(
		archive_name: impl Into<String>,
		bytes: Vec<u8>,
		encoding: impl Into<String>,
	) -> Self {
		let hash = hash_bytes(&bytes);

		Self {
			archive_name: archive_name.into(),
			bytes,
			encoding: encoding.into(),
			hash,
			original: None,
		}
	}

	/// Создаёт запись с исходными байтами: отмена вернёт файл к архиву.
	pub fn with_original(
		archive_name: impl Into<String>,
		bytes: Vec<u8>,
		encoding: impl Into<String>,
		original: Vec<u8>,
	) -> Self {
		let mut entry = Self::new(archive_name, bytes, encoding);

		entry.original = Some(original);

		entry
	}
}

/// Очередь несохранённых записей архива.
///
/// Живёт в [`Documents`] рядом с открытыми документами: `sxmle_save` включает
/// её в одну пересборку архива с документами, выход из режима AI очищает.
/// Ключ — имя записи без учёта регистра (Windows), написание сохраняется как
/// в central directory.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PendingEntries {
	/// Записи по имени в нижнем регистре.
	items: BTreeMap<String, PendingEntry>,
}

impl PendingEntries {
	/// Пустая очередь.
	pub fn new() -> Self {
		Self::default()
	}

	/// Добавляет или заменяет запись с тем же именем (без учёта регистра).
	pub fn add(&mut self, entry: PendingEntry) {
		self.items.insert(entry.archive_name.to_lowercase(), entry);
	}

	/// Запись по имени; None — несохранённой записи с таким именем нет.
	pub fn get(&self, archive_name: &str) -> Option<&PendingEntry> {
		self.items.get(&archive_name.to_lowercase())
	}

	/// Есть ли несохранённая запись с таким именем.
	pub fn contains(&self, archive_name: &str) -> bool {
		self.items.contains_key(&archive_name.to_lowercase())
	}

	/// Все записи по возрастанию имени.
	pub fn list(&self) -> Vec<PendingEntry> {
		self.items.values().cloned().collect()
	}

	/// Имена всех записей в написании central directory.
	pub fn names(&self) -> Vec<String> {
		self.items
			.values()
			.map(|entry| entry.archive_name.clone())
			.collect()
	}

	/// Забирает запись из очереди.
	pub fn take(&mut self, archive_name: &str) -> Option<PendingEntry> {
		self.items.remove(&archive_name.to_lowercase())
	}

	/// Забирает все записи, очищая очередь.
	pub fn take_all(&mut self) -> Vec<PendingEntry> {
		std::mem::take(&mut self.items).into_values().collect()
	}

	/// Очищает очередь.
	pub fn clear(&mut self) {
		self.items.clear();
	}

	/// Сколько записей ждёт сохранения.
	pub fn count(&self) -> usize {
		self.items.len()
	}

	/// Очередь пуста.
	pub fn is_empty(&self) -> bool {
		self.items.is_empty()
	}
}

#[cfg(test)]
mod tests;
