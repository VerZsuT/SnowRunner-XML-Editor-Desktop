import type {
	EpfExportItem,
	EpfExportManyReport,
	EpfImportItem,
	EpfImportManyReport,
	EpfScanReport,
	EpfScope
} from './bindings'
import { commands } from './bindings'
import { call } from './invoke'

/**
 * Пакетный обмен `.epf`.
 *
 * Одиночные импорт и экспорт живут в {@link DocumentClient}: они работают с
 * открытым документом. Пакетные команды документ не открывают: Rust читает
 * файлы, собирает графы автомобилей и сам закрывает временно открытые
 * документы.
 */
export interface EpfTransferClient {
	/** Читает один или несколько файлов `.epf`; ошибка файла не прерывает остальные. */
	scan(paths: string[]): Promise<EpfScanReport>

	/** Импортирует выбранные автомобили с графом и сразу пишет архивы. */
	importMany(items: EpfImportItem[], scope: EpfScope): Promise<EpfImportManyReport>

	/** Экспортирует выбранные автомобили в один файл `.epf`. */
	exportMany(items: EpfExportItem[], path: string, scope: EpfScope): Promise<EpfExportManyReport>
}

/** Клиент пакетных команд `.epf`. */
export const epfTransferClient: EpfTransferClient = {
	scan: paths => call(commands.scanEpf(paths)),
	importMany: (items, scope) => call(commands.importEpfMany(items, scope)),
	exportMany: (items, path, scope) => call(commands.exportEpfMany(path, items, scope))
}
