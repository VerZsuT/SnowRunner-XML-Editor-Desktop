/**
 * Счётчик версии редактора.
 *
 * Сессии документов (`DocumentSession`) — мутабельные объекты: `revision` и
 * `dirty` меняются внутри класса, и zustand этих изменений не видит. Поэтому
 * подписка сессии увеличивает версию стора, а страница подписана на неё и
 * перерисовывает UI-снимок. Сами сессии в сторе не хранятся: страница остаётся
 * композицией хуков и ref-ов.
 */

import { create } from 'zustand'

/** Состояние редактора: только UI-снимок. */
interface EditorState {
	/** Версия: растёт при каждой мутации открытой сессии. */
	version: number

	/** Увеличивает версию: подписчики перерисовываются. */
	bump(): void
}

/** Стор редактора: счётчик версии для перерисовки на мутации сессий. */
export const useEditorStore = create<EditorState>()(set => ({
	version: 0,
	bump: () => set(state => ({ version: state.version + 1 }))
}))

/** Увеличивает версию редактора: слушатель `DocumentSession.subscribe`. */
export function bumpEditor(): void {
	useEditorStore.getState().bump()
}
