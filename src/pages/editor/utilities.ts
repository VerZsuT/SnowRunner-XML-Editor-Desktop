/**
 * Общие функции и константы страницы редактора.
 *
 * Меню, имя файла и текст ошибки от состояния страницы не зависят, поэтому
 * живут отдельно от `editor.tsx`; сюда же вынесены значения диалогов по умолчанию.
 */

import type { EpfScope } from '@/api/bindings'
import { createElement } from 'react'
import type { ReactNode } from 'react'
import type { ResetScope } from './components/reset-dialog'

/** Минимальное время показа окна сохранения: короткая запись не должна мигать. */
export const SAVE_MODAL_MIN_MS = 500

/** По умолчанию в диалоге сброса включены все области. */
export const DEFAULT_RESET_SCOPE: ResetScope = {
	main: true,
	related: true,
	addons: true,
	actions: true
}

/** По умолчанию в диалоге состава `.epf` включены все разделы. */
export const DEFAULT_EPF_SCOPE: EpfScope = {
	main: true,
	related: true,
	addons: true,
	actions: true
}

/** Пункт меню с иконкой справа, как в 1.4.0. */
export function menuLabel(text: string, icon: ReactNode): ReactNode {
	return createElement(
		'span',
		{ className: 'editor-menu-item' },
		createElement('span', null, text),
		icon
	)
}

/** Имя файла с расширением. */
export function fileName(path: string): string {
	return path.split(/[\\/]/).pop() ?? path
}

/** Текст ошибки. */
export function toMessage(reason: unknown): string {
	return reason instanceof Error ? reason.message : String(reason)
}
