/**
 * Игровые переводы и заголовок редактора.
 *
 * Переводы нужны заголовку и подписям групп; при ошибке загрузки остаются
 * ключи перевода и имена файлов, поэтому ошибка не показывается.
 */

import type { GameTexts } from '@/api/bindings'
import { translate } from '@/api/texts'
import { prettyString } from '@/utilities/strings'
import { useEffect, useState } from 'react'
import type { EditorData } from './use-editor-session'

/** Тексты редактора: игровые переводы и заголовок. */
export interface EditorTextsResult {
	/** Игровые переводы; `null`, пока они не загружены. */
	gameTexts: GameTexts | null

	/** Заголовок редактора. */
	title: string
}

/**
 * Загружает игровые переводы и строит заголовок редактора.
 * @param loadTexts Загрузчик переводов: подменяется в тестах.
 * @param data Открытый документ редактора.
 * @param name Имя файла трака без расширения.
 * @returns Переводы и заголовок.
 */
export function useEditorTexts(
	loadTexts: () => Promise<GameTexts>,
	data: EditorData | null,
	name: string
): EditorTextsResult {
	const [gameTexts, setGameTexts] = useState<GameTexts | null>(null)

	useEffect(() => {
		let cancelled = false

		void (async () => {
			try {
				const value = await loadTexts()

				if (!cancelled) {
					setGameTexts(value)
				}
			} catch {
				// Переводы не обязательны: без них остаются ключи и имена файлов.
			}
		})()

		return () => {
			cancelled = true
		}
	}, [loadTexts])

	return { gameTexts, title: getTitle(data, name, gameTexts) }
}

/** Заголовок редактора: перевод имени из UI-блока, ключ или имя файла. */
function getTitle(data: EditorData | null, name: string, texts: GameTexts | null): string {
	const uiDesc = data?.truck.gameData?.uiDesc
	const uiName = uiDesc?.defaultRegion?.uiName ?? uiDesc?.uiName
	const key = uiName ? uiName.value ?? uiName.defaultValue : null

	return translate(texts, key, data?.session.modName)
		?? (key ? String(key) : prettyString(name).toUpperCase())
}
