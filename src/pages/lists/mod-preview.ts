import { modPreview } from '@/api/mods'

/**
 * Кэш PNG-превью модов: один запрос на пару «мод/текстура».
 *
 * Ключ приводится к нижнему регистру: имена файлов в XML и на диске могут
 * расходиться по регистру. Значение — промис, который всегда завершается
 * успешно: ошибка команды превращается в `null` («картинки нет»), поэтому
 * карточка не получает вечную ошибку.
 */
const previews = new Map<string, Promise<string | null>>()

/** Ключ кэша пары «мод/текстура». */
function previewKey(modName: string, texture: string): string {
	return `${modName}/${texture}`.toLowerCase()
}

/**
 * Превью мода по имени мода и текстуре.
 * @param modName Имя мода.
 * @param texture Имя PNG-иконки из `UiIcon328x458`.
 * @returns `data:`-ссылка или `null`, если картинки нет.
 */
export function loadModPreview(modName: string, texture: string): Promise<string | null> {
	const key = previewKey(modName, texture)
	const cached = previews.get(key)

	if (cached) {
		return cached
	}

	// Синхронная ошибка команды тоже должна стать `null`, а не исключением.
	const promise = Promise.resolve()
		.then(() => modPreview(modName, texture))
		.catch(() => null)

	previews.set(key, promise)

	return promise
}

/** Забывает кэш: после добавления, удаления и синхронизации модов. */
export function invalidateModPreviews(): void {
	previews.clear()
}
