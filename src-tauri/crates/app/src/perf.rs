//! Трассировка фаз массового обмена `.epf` (план 13, §4.1).
//!
//! Включается фичей `perf-trace`: `cargo test --features perf-trace` или
//! `npx tauri build --no-bundle -- --features perf-trace`. Метки печатаются в
//! stderr строками `[perf] <фаза>: <мс>`, публичные DTO и поведение при этом
//! не меняются. Без фичи [`Phase::start`] возвращает пустую структуру, а её
//! `Drop` ничего не делает: вызовы инлайнятся и не стоят ничего.

/// Замер участка: при выходе из области печатает длительность.
pub struct Phase {
	#[cfg(feature = "perf-trace")]
	label: &'static str,
	#[cfg(feature = "perf-trace")]
	started: Option<std::time::Instant>,
}

impl Phase {
	/// Начинает замер; без фичи — no-op.
	pub fn start(label: &'static str) -> Self {
		#[cfg(feature = "perf-trace")]
		{
			Self {
				label,
				started: Some(std::time::Instant::now()),
			}
		}

		#[cfg(not(feature = "perf-trace"))]
		{
			let _ = label;

			Self {}
		}
	}

	/// Выполняет действие под замером фазы.
	pub fn with<T>(label: &'static str, action: impl FnOnce() -> T) -> T {
		let _phase = Self::start(label);

		action()
	}

	/// Завершает замер и печатает его до конца области видимости.
	///
	/// Нужен фазам, которые должны закончиться раньше функции (цикл пакета,
	/// await записи), но продолжить работу в той же функции.
	pub fn end(mut self) {
		self.finish();
	}

	/// Печатает замер один раз.
	fn finish(&mut self) {
		#[cfg(feature = "perf-trace")]
		if let Some(started) = self.started.take() {
			eprintln!(
				"[perf] {}: {:.1} мс",
				self.label,
				started.elapsed().as_secs_f64() * 1000.0
			);
		}
	}
}

impl Drop for Phase {
	fn drop(&mut self) {
		self.finish();
	}
}

/// Числовая метка фазы: число документов, файлов, аддонов, байт.
pub fn count(label: &'static str, value: impl Into<u64>) {
	#[cfg(feature = "perf-trace")]
	eprintln!("[perf] {label}: {}", value.into());

	#[cfg(not(feature = "perf-trace"))]
	{
		let _ = (label, value);
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn замер_возвращает_результат() {
		assert_eq!(Phase::with("тест", || 2 + 2), 4);
		count("тест", 4_u32);
	}
}
