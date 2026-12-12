import type { ErrorCode } from './bindings'
import { CommandFailure } from './invoke'
import { T } from '@/utilities/localization'

/**
 * Текст ошибки команды или исключения для сообщения интерфейса.
 *
 * Коды, у которых есть свой текст (режим AI, занятый архив, права на записи),
 * переводятся; остальные показывают сообщение ядра.
 */
export function errorMessage(reason: unknown): string {
	if (reason instanceof CommandFailure) {
		return localizedErrorText(reason.code) ?? reason.message
	}

	return reason instanceof Error ? reason.message : String(reason)
}

/** Текст для кода ошибки; `null` — у кода нет отдельного сообщения. */
export function localizedErrorText(code: ErrorCode): string | null {
	switch (code) {
		case 'aiModeActive':
			return T.errors.aiModeActive
		case 'archiveLocked':
			return T.errors.archiveLocked
		case 'cancelled':
			return T.errors.cancelled
		case 'accessDenied':
			return T.errors.accessDenied
		default:
			return null
	}
}

/** Ошибка означает, что мутирующая команда вызвана в активном режиме AI. */
export function isAiModeActive(reason: unknown): boolean {
	return reason instanceof CommandFailure && reason.code === 'aiModeActive'
}

/** Ошибка означает, что архив занят игрой или другим процессом. */
export function isArchiveLocked(reason: unknown): boolean {
	return reason instanceof CommandFailure && reason.code === 'archiveLocked'
}
