/** Параметры страницы редактора. */

import type { GameTexts } from '@/api/bindings'
import type { DocumentClient } from '@/api/documents'

/** Параметры страницы редактора. */
export interface EditorPageProps {
	/** Имя файла трака без расширения. */
	name: string

	/** Вид документа: трак или прицеп. */
	kind?: 'truck' | 'trailer'

	/** Мод, из которого открыт файл. */
	modName?: string | null

	/** Вернуться к списку. */
	onBack(): void

	/** Клиент команд: подменяется в тестах. */
	client?: DocumentClient

	/** Загрузчик игровых переводов: подменяется в тестах. */
	texts?(): Promise<GameTexts>

	/** Файлы сохранены: списки должны перечитать имена и метки. */
	onSaved?(): void
}
