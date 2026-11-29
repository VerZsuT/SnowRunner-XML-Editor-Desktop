import type { LegacyCandidateDto, LegacyReportDto } from '@/api/bindings'
import { legacyImport, legacyProbe, legacyScan } from '@/api/legacy'

/** Клиент окна импорта данных 1.4.0: подменяется в тестах. */
export interface LegacyImportClient {
	/** Сканирует стандартные места. */
	scan(): Promise<LegacyCandidateDto[]>

	/** Проверяет каталог, выбранный вручную. */
	probe(path: string): Promise<LegacyCandidateDto | null>

	/** Переносит данные; распаковка не выполняется. */
	import(path: string): Promise<LegacyReportDto>

	/** Перезагружает окно после импорта. */
	reload(): void
}

/** Клиент команд ядра. */
export const legacyImportClient: LegacyImportClient = {
	scan: legacyScan,
	probe: legacyProbe,
	import: legacyImport,
	reload: () => window.location.reload()
}
