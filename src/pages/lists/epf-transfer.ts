import type { EpfScanEntry, EpfScanReport, VehicleFile } from '@/api/bindings'
import { prettyString } from '@/utilities/strings'
import type { VehicleSource } from './utilities'
import { matchesVehicleSearch, sortVehicles, vehicleSource } from './utilities'

/** Категория строк модалки: траки или прицепы. */
export type TransferCategory = 'trucks' | 'trailers'

/**
 * Причина, по которой строку нельзя выбрать: нет файла в архиве, запись без
 * данных, либо ограничений нет.
 */
export type TransferReason = 'missing' | 'empty' | null

/** Файл-источник записи автомобиля: один `.epf` и запись в нём. */
export interface TransferSource {
	/** Путь файла `.epf`. */
	path: string

	/** Имя файла `.epf`. */
	label: string

	/** Запись автомобиля в файле. */
	entry: EpfScanEntry
}

/** Строка списка импорта или экспорта. */
export interface TransferRow {
	/** Ключ строки: `name|isTrailer|dlc|mod`. */
	key: string

	/** Файл автомобиля в архиве; для отсутствующего — псевдофайл из записи. */
	file: VehicleFile

	/** Название для человека. */
	name: string

	/** Категория строки. */
	category: TransferCategory

	/** Файл есть в архиве и запись не пуста: строку можно выбрать. */
	available: boolean

	/** Почему строку нельзя выбрать. */
	reason: TransferReason

	/** Все файлы `.epf`, где есть этот автомобиль; лучший источник — первый. */
	sources: TransferSource[]

	/** Выбранный источник в {@link sources}. */
	sourceIndex: number

	/** Редактируемых атрибутов в выбранной записи. */
	attributes: number

	/** Записей связанных документов в выбранной записи. */
	related: number

	/** Записей аддонов в выбранной записи. */
	addons: number

	/** Блоков действий в выбранной записи. */
	actions: number

	/** Дата экспорта выбранной записи, RFC 3339 UTC; `null` — 3.0. */
	exportedAt: string | null
}

/** Фильтры модалки импорта/экспорта: свои, от основного списка не зависят. */
export interface TransferFilters {
	/** Источник файла в архиве. */
	source: VehicleSource

	/** Класс трака; пусто — все. */
	truckType: string

	/** Поиск по имени. */
	search: string
}

/** Ключ записи: имя, признак прицепа, DLC и мод. */
function keyOf(name: string, isTrailer: boolean, dlc: string | null, modName: string | null): string {
	return `${name}|${isTrailer}|${dlc ?? ''}|${modName ?? ''}`
}

/**
 * Ключ записи `.epf`; совпадает с {@link vehicleKey} для того же автомобиля.
 * @param entry Запись из сканирования.
 * @returns Ключ записи.
 */
export function entryKey(entry: EpfScanEntry): string {
	return keyOf(entry.name, entry.isTrailer, entry.dlc ?? null, entry.modName ?? null)
}

/**
 * Ключ файла архива; совпадает с {@link entryKey} для того же автомобиля.
 * @param file Файл автомобиля.
 * @param category Категория строки.
 * @returns Ключ файла.
 */
export function vehicleKey(file: VehicleFile, category: TransferCategory): string {
	return keyOf(file.name, category === 'trailers', file.dlc ?? null, file.modName ?? null)
}

/** Есть ли в записи что переносить: атрибуты, действия, связанные или аддоны. */
function isEmptyEntry(entry: EpfScanEntry): boolean {
	return entry.attributes === 0 && entry.actions === 0 && entry.related === 0 && entry.addons === 0
}

/** Время экспорта для сортировки: `null` и невалидная дата — самые старые. */
function exportTime(value: string | null): number {
	if (!value) {
		return Number.NEGATIVE_INFINITY
	}

	const time = Date.parse(value)

	return Number.isNaN(time) ? Number.NEGATIVE_INFINITY : time
}

/** Более свежий источник идёт первым; пустые записи — после записей с данными. */
function compareSources(left: TransferSource, right: TransferSource): number {
	const empty = Number(isEmptyEntry(left.entry)) - Number(isEmptyEntry(right.entry))

	if (empty !== 0) {
		return empty
	}

	const leftTime = exportTime(left.entry.exportedAt)
	const rightTime = exportTime(right.entry.exportedAt)

	if (leftTime === rightTime) {
		return 0
	}

	return leftTime > rightTime ? -1 : 1
}

/** Псевдофайл отсутствующего в архиве автомобиля: данных для показа хватает. */
function pseudoFile(entry: EpfScanEntry): VehicleFile {
	return {
		name: entry.name,
		path: entry.name,
		archiveName: entry.name,
		truckType: null,
		dlc: entry.dlc ?? null,
		modName: entry.modName ?? null,
		uiName: null,
		uiIcon: null
	}
}

/** Название для человека: игровой ключ или имя файла без `_`. */
function rowName(file: VehicleFile): string {
	return file.uiName?.trim() || prettyString(file.name)
}

/**
 * Строки импорта по результату сканирования.
 *
 * Записи одного автомобиля из разных файлов группируются: первый источник —
 * самый свежий непустой. Отсутствующий в архиве автомобиль получает
 * псевдофайл и недоступен, запись без данных — тоже.
 * @param scan Результат сканирования `.epf`.
 * @param category Категория строк.
 * @param files Файлы архива этой категории.
 * @returns Строки импорта в порядке первого появления.
 */
export function buildImportRows(
	scan: EpfScanReport,
	category: TransferCategory,
	files: VehicleFile[]
): TransferRow[] {
	const archive = new Map<string, VehicleFile>()

	for (const file of files) {
		archive.set(vehicleKey(file, category), file)
	}

	const trailer = category === 'trailers'
	const groups = new Map<string, TransferSource[]>()

	for (const file of scan.files) {
		for (const entry of file.entries) {
			if (entry.isTrailer !== trailer) {
				continue
			}

			const key = entryKey(entry)
			const sources = groups.get(key) ?? []

			sources.push({ path: file.path, label: file.name, entry })
			groups.set(key, sources)
		}
	}

	const rows: TransferRow[] = []

	for (const [key, sources] of groups) {
		sources.sort(compareSources)
		const best = sources[0]
		const entry = best.entry
		const found = archive.get(key) ?? null
		const reason: TransferReason = found === null
			? 'missing'
			: isEmptyEntry(entry) ? 'empty' : null
		const file = found ?? pseudoFile(entry)

		rows.push({
			key,
			file,
			name: rowName(file),
			category,
			available: reason === null,
			reason,
			sources,
			sourceIndex: 0,
			attributes: entry.attributes,
			related: entry.related,
			addons: entry.addons,
			actions: entry.actions,
			exportedAt: entry.exportedAt ?? null
		})
	}

	return rows
}

/**
 * Строки экспорта: все файлы категории доступны.
 * @param files Файлы архива этой категории.
 * @param category Категория строк.
 * @returns Строки экспорта в порядке файлов.
 */
export function buildExportRows(files: VehicleFile[], category: TransferCategory): TransferRow[] {
	return files.map(file => ({
		key: vehicleKey(file, category),
		file,
		name: rowName(file),
		category,
		available: true,
		reason: null,
		sources: [],
		sourceIndex: 0,
		attributes: 0,
		related: 0,
		addons: 0,
		actions: 0,
		exportedAt: null
	}))
}

/**
 * Подходит ли доступная строка фильтрам источника, класса и поиска.
 *
 * Повторяет правила `filterVehicles` основного списка, но без создания
 * массива на каждую строку: у модалки нет избранного и изменённых.
 * @param row Строка модалки.
 * @param filters Фильтры модалки.
 * @returns Подходит ли строка фильтрам.
 */
function matchesAvailableRow(row: TransferRow, filters: TransferFilters): boolean {
	// У модалки в источниках только «все», игра, DLC и моды.
	if (filters.source !== 'all' && vehicleSource(row.file) !== filters.source) {
		return false
	}

	if (filters.truckType && row.file.truckType !== filters.truckType) {
		return false
	}

	return matchesVehicleSearch(row.file, filters.search, row.name)
}

/**
 * Фильтрует строки: доступные — по правилам основного списка, недоступные
 * видны только при «Все источники»/«Все классы», чтобы не прятать конфликт
 * с текущим архивом. Поиск идёт по имени файла и названию.
 * @param rows Строки модалки.
 * @param filters Фильтры модалки.
 * @returns Отфильтрованные строки в прежнем порядке.
 */
export function filterTransferRows(rows: TransferRow[], filters: TransferFilters): TransferRow[] {
	return rows.filter(row => (
		row.available
			? matchesAvailableRow(row, filters)
			: filters.source === 'all'
				&& filters.truckType === ''
				&& matchesVehicleSearch(row.file, filters.search, row.name)
	))
}

/**
 * Сортирует строки: доступные — как основной список, недоступные — в конце
 * по названию.
 * @param rows Строки модалки.
 * @returns Новый отсортированный массив.
 */
export function sortTransferRows(rows: TransferRow[]): TransferRow[] {
	const available: TransferRow[] = []
	const missing: TransferRow[] = []

	for (const row of rows) {
		(row.available ? available : missing).push(row)
	}

	const byFile = new Map<VehicleFile, TransferRow>()

	for (const row of available) {
		byFile.set(row.file, row)
	}

	const sorted = sortVehicles(available.map(row => row.file))
		.map(file => byFile.get(file))
		.filter((row): row is TransferRow => row !== undefined)

	missing.sort((left, right) => left.name.localeCompare(right.name))

	return [...sorted, ...missing]
}
