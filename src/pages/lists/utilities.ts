import type { GameTexts, VehicleFile } from '@/api/bindings'
import { translate } from '@/api/texts'
import { prettyString } from '@/utilities/strings'

/** Источник файла автомобиля. */
export type VehicleSource = 'all' | 'main' | 'dlc' | 'mods' | 'favorites' | 'edited'

/** Источник файла: мод, DLC или основная игра. */
export type FileSource = 'main' | 'dlc' | 'mods'

/** Фильтры списка автомобилей. */
export interface VehicleFilters {
	/** Источник файлов. */
	source: VehicleSource

	/** Класс трака. */
	truckType: string

	/** Строка поиска: слова через пробел или `_`. */
	search: string

	/**
	 * Название для человека: по нему тоже идёт поиск.
	 * Без подписи остаётся только имя файла (`ank_mk38`).
	 */
	label?(file: VehicleFile): string

	/** Избранные файлы. */
	favorites?: ReadonlySet<string>

	/** Изменённые файлы. */
	edited?: ReadonlySet<string>
}

/** Пустой набор: фильтры по пользовательским спискам по умолчанию не активны. */
const EMPTY: ReadonlySet<string> = new Set()

/**
 * Название автомобиля для человека: игровой перевод, ключ `UiName` или имя файла.
 * @param file Файл автомобиля.
 * @param texts Игровые переводы.
 * @returns Название без пустых значений.
 */
export function vehicleName(file: VehicleFile, texts: GameTexts | null): string {
	return translate(texts, file.uiName, file.modName)
		?? file.uiName?.trim()
		?? prettyString(file.name).toUpperCase()
}

/**
 * Приводит текст к виду для поиска: нижний регистр, `_` как пробел.
 * @param text Текст.
 * @returns Текст для сравнения.
 */
function normalizeSearch(text: string): string {
	return text.toLowerCase().replaceAll('_', ' ')
}

/**
 * Слова поискового запроса: разделители — пробелы и `_`.
 * @param search Строка поиска.
 * @returns Слова в нижнем регистре; пустой запрос даёт пустой массив.
 */
export function searchTokens(search: string): string[] {
	return normalizeSearch(search).split(/\s+/).filter(Boolean)
}

/** Отрезок названия: совпавшая с поиском часть или обычный текст. */
export interface SearchSegment {
	/** Текст отрезка. */
	text: string

	/** Отрезок совпал с поиском. */
	match: boolean
}

/**
 * Делит название на отрезки для подсветки. Запрос целиком подсвечивается,
 * если встречается подряд («western star»); иначе подсвечивается каждое слово
 * отдельно — так же, как фильтр ищет слова независимо («zikz 6» в «ZiKZ 5368»).
 * @param text Название.
 * @param search Строка поиска.
 * @returns Отрезки названия по порядку; пустой поиск даёт один обычный отрезок.
 */
export function searchSegments(text: string, search: string): SearchSegment[] {
	const tokens = searchTokens(search)
	const haystack = normalizeSearch(text)

	// Вне ASCII `toLowerCase` может менять длину строки — тогда индексы не совпадут.
	if (tokens.length === 0 || haystack.length !== text.length) {
		return [{ text, match: false }]
	}

	const ranges = tokenRanges(haystack, tokens)

	return ranges.length === 0 ? [{ text, match: false }] : splitRanges(text, mergeRanges(ranges))
}

/**
 * Диапазоны совпадений: сначала поиск всего запроса подряд, иначе — по словам.
 * @param haystack Название для сравнения.
 * @param tokens Слова запроса.
 * @returns Диапазоны в названии.
 */
function tokenRanges(haystack: string, tokens: string[]): Array<[number, number]> {
	const phrase = allRanges(haystack, tokens.join(' '))

	return phrase.length > 0 ? phrase : tokens.flatMap(token => allRanges(haystack, token))
}

/**
 * Все вхождения образца в текст.
 * @param haystack Текст.
 * @param needle Образец.
 * @returns Диапазоны вхождений.
 */
function allRanges(haystack: string, needle: string): Array<[number, number]> {
	const ranges: Array<[number, number]> = []

	if (!needle) {
		return ranges
	}

	for (let at = haystack.indexOf(needle); at >= 0; at = haystack.indexOf(needle, at + needle.length)) {
		ranges.push([at, at + needle.length])
	}

	return ranges
}

/**
 * Объединяет пересекающиеся диапазоны: слова запроса могут вкладываться друг в друга.
 * @param ranges Диапазоны в произвольном порядке.
 * @returns Отсортированные непересекающиеся диапазоны.
 */
function mergeRanges(ranges: Array<[number, number]>): Array<[number, number]> {
	const sorted = [...ranges].sort((left, right) => left[0] - right[0] || left[1] - right[1])
	const merged: Array<[number, number]> = []

	for (const [start, end] of sorted) {
		const last = merged.at(-1)

		if (last && start <= last[1]) {
			last[1] = Math.max(last[1], end)
			continue
		}

		merged.push([start, end])
	}

	return merged
}

/**
 * Режет название по диапазонам совпадений.
 * @param text Название.
 * @param ranges Непересекающиеся диапазоны по порядку.
 * @returns Отрезки названия.
 */
function splitRanges(text: string, ranges: Array<[number, number]>): SearchSegment[] {
	const segments: SearchSegment[] = []
	let at = 0

	for (const [start, end] of ranges) {
		if (start > at) {
			segments.push({ text: text.slice(at, start), match: false })
		}

		segments.push({ text: text.slice(start, end), match: true })
		at = end
	}

	if (at < text.length) {
		segments.push({ text: text.slice(at), match: false })
	}

	return segments
}

/**
 * Подходит ли файл поисковому запросу: каждое слово запроса должно найтись
 * в имени файла или в названии для человека. Пробел в названии трака
 * («western star») совпадает с `_` в имени файла (`western_star_6900xd`).
 * @param file Файл автомобиля.
 * @param tokens Слова запроса.
 * @param label Название для человека.
 * @returns Подходит ли файл запросу.
 */
function matchesSearch(file: VehicleFile, tokens: string[], label: string): boolean {
	if (tokens.length === 0) {
		return true
	}

	const text = `${normalizeSearch(file.name)} ${normalizeSearch(label)}`

	return tokens.every(token => text.includes(token))
}

/**
 * Подходит ли файл поисковому запросу списка.
 *
 * Общая функция для основного списка и модалки импорта/экспорта: правила
 * поиска у них одинаковые, но фильтры независимые.
 * @param file Файл автомобиля.
 * @param search Строка поиска.
 * @param label Название для человека.
 * @returns Подходит ли файл запросу.
 */
export function matchesVehicleSearch(file: VehicleFile, search: string, label: string): boolean {
	return matchesSearch(file, searchTokens(search), label)
}

/**
 * Источник файла: мод, DLC или основная игра.
 * @param file Файл автомобиля.
 * @returns Источник файла.
 */
export function vehicleSource(file: VehicleFile): FileSource {
	if (file.modName) {
		return 'mods'
	}

	return file.dlc ? 'dlc' : 'main'
}

/**
 * Подходит ли файл выбранному источнику: пользовательские списки проверяются по имени.
 * @param file Файл автомобиля.
 * @param source Выбранный источник.
 * @param favorites Имена избранных файлов.
 * @param edited Имена изменённых файлов.
 * @returns Подходит ли файл источнику.
 */
function matchesSource(
	file: VehicleFile,
	source: VehicleSource,
	favorites: ReadonlySet<string>,
	edited: ReadonlySet<string>
): boolean {
	switch (source) {
		case 'all': return true
		case 'favorites': return favorites.has(file.name)
		case 'edited': return edited.has(file.name)
		default: return vehicleSource(file) === source
	}
}

/**
 * Фильтрует список по источнику, классу и поиску по имени.
 * @param files Файлы автомобилей.
 * @param filters Фильтры.
 * @returns Отфильтрованные файлы.
 */
export function filterVehicles(files: VehicleFile[], filters: VehicleFilters): VehicleFile[] {
	const tokens = searchTokens(filters.search)
	const favorites = filters.favorites ?? EMPTY
	const edited = filters.edited ?? EMPTY

	return files.filter(file => (
		matchesSource(file, filters.source, favorites, edited)
		&& (!filters.truckType || file.truckType === filters.truckType)
		&& matchesSearch(file, tokens, filters.label?.(file) ?? '')
	))
}

/** Порядок источников в общем списке. */
const SOURCE_ORDER: Record<FileSource, number> = {
	main: 0,
	dlc: 1,
	mods: 2
}

/**
 * Сортирует файлы по источнику и имени.
 * @param files Файлы автомобилей.
 * @returns Новый отсортированный массив.
 */
export function sortVehicles(files: VehicleFile[]): VehicleFile[] {
	return [...files].sort((left, right) => (
		SOURCE_ORDER[vehicleSource(left)] - SOURCE_ORDER[vehicleSource(right)]
		|| left.name.localeCompare(right.name)
		|| (left.dlc ?? '').localeCompare(right.dlc ?? '')
		|| (left.modName ?? '').localeCompare(right.modName ?? '')
	))
}
