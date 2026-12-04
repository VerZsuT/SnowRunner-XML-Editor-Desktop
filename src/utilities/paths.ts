/**
 * Ключ пути для сравнения строк.
 *
 * Rust отдаёт пути документов из имён записей zip (`[media]/classes`, `trucks/…`),
 * то есть с прямыми слэшами, а watcher сообщает файл так, как его вернула файловая
 * система, — с обратными. Windows не различает ни слэши, ни регистр, поэтому пути
 * сравниваются по такому ключу, а не по самой строке.
 */
export function pathKey(path: string): string {
	return path.replace(/\\/g, '/').toLowerCase()
}

/** Совпадают ли пути с точностью до слэшей и регистра. */
export function samePath(left: string, right: string): boolean {
	return pathKey(left) === pathKey(right)
}
