import type {
	AiCallDto,
	AiExitReportDto,
	AiGrantDto,
	AiPendingDto,
	AiSessionDto,
	AiSetupDto,
	AiStatusDto
} from './bindings'
import { commands } from './bindings'
import { call } from './invoke'

export type {
	AiCallDto,
	AiExitReportDto,
	AiGrantDto,
	AiPendingDto,
	AiSessionDto,
	AiSetupDto,
	AiStatusDto
}

/** Статус режима AI и MCP; архив не читается, поэтому дёшево опрашивать. */
export async function aiStatus(): Promise<AiStatusDto> {
	return call(commands.aiStatus())
}

/** Входит в режим AI: бэкап архива, блокировка интерфейса, право записи. */
export async function aiEnter(): Promise<AiStatusDto> {
	return call(commands.aiEnter())
}

/** Выходит из режима AI: сохраняет или отменяет несохранённые правки. */
export async function aiExit(saveDirty: boolean): Promise<AiExitReportDto> {
	return call(commands.aiExit(saveDirty))
}

/** Данные подключения MCP-клиента: путь к exe и аргументы запуска. */
export async function aiSetup(): Promise<AiSetupDto> {
	return call(commands.aiSetup())
}

/** Отклоняет ожидающий запрос доступа агента. */
export async function aiDeny(): Promise<AiStatusDto> {
	return call(commands.aiDeny())
}

/**
 * Разрешает ожидающий запрос доступа.
 * @param remember «Больше не спрашивать»: для чтения — доступ ко всем записям,
 * для записи — перечисленные в запросе записи до выхода из режима.
 */
export async function aiApprove(remember: boolean | null = null): Promise<AiStatusDto> {
	return call(commands.aiApprove(remember))
}

/**
 * Отзывает разрешение на записи архива.
 * @param mode Режим разрешения: `read` или `write`.
 * @param archiveName Имя записи; `null` — отозвать чтение всех записей.
 */
export async function aiRevoke(mode: string, archiveName: string | null = null): Promise<AiStatusDto> {
	return call(commands.aiRevoke(mode, archiveName))
}
