import type { ErrorCode } from '@/api/bindings'
import { errorMessage, localizedErrorText } from '@/api/errors'
import { CommandFailure } from '@/api/invoke'
import { T } from '@/utilities/localization'
import { describe, expect, it } from 'vitest'

/** Ошибка команды с указанным кодом. */
function failure(code: ErrorCode, message = 'сообщение ядра'): CommandFailure {
	return new CommandFailure({ code, message, path: null })
}

describe('текст ошибки по коду', () => {
	it('переводит отмену операции', () => {
		expect(localizedErrorText('cancelled')).toBe(T.errors.cancelled)
	})

	it('переводит режим AI, занятый архив и права на записи', () => {
		expect(localizedErrorText('aiModeActive')).toBe(T.errors.aiModeActive)
		expect(localizedErrorText('archiveLocked')).toBe(T.errors.archiveLocked)
		expect(localizedErrorText('accessDenied')).toBe(T.errors.accessDenied)
	})

	it('для остальных кодов отдельного текста нет', () => {
		expect(localizedErrorText('internal')).toBeNull()
		expect(localizedErrorText('conflict')).toBeNull()
	})
})

describe('сообщение ошибки', () => {
	it('показывает перевод отмены вместо сообщения ядра', () => {
		expect(errorMessage(failure('cancelled', 'operation aborted'))).toBe(T.errors.cancelled)
	})

	it('для непереведённого кода оставляет сообщение ядра', () => {
		expect(errorMessage(failure('internal', 'сбой чтения'))).toBe('сбой чтения')
	})

	it('возвращает текст обычного исключения', () => {
		expect(errorMessage(new Error('нет связи'))).toBe('нет связи')
	})
})
