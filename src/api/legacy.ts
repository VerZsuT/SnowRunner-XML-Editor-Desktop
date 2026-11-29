import type { LegacyCandidateDto, LegacyReportDto } from './bindings'
import { commands } from './bindings'
import { call } from './invoke'

/** Найденные каталоги 1.4.0. */
export async function legacyScan(): Promise<LegacyCandidateDto[]> {
	return (await commands.legacyScan()).candidates
}

/** Проверяет каталог, выбранный вручную; null — данных 1.4.0 нет. */
export async function legacyProbe(path: string): Promise<LegacyCandidateDto | null> {
	return commands.legacyProbe(path)
}

/** Переносит данные 1.4.0; распаковка архива выполняется отдельно. */
export async function legacyImport(path: string): Promise<LegacyReportDto> {
	return call(commands.legacyImport(path))
}
