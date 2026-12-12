/**
 * Обмен параметрами `.epf`: состав данных, системные диалоги файла и импорт
 * с перечитыванием моделей.
 *
 * Импорт меняет только память: файл попадает на диск обычным сохранением.
 * Документы, уже показанные в редакторе, получают новую версию через `sync`;
 * изменённые, но не открытые аддоны и связанные файлы попадают в `hiddenImports`
 * и сохраняются общей кнопкой сохранения.
 */

import { isArchiveChanged } from '@/api/archive'
import type { EpfScope } from '@/api/bindings'
import type { DocumentClient, DocumentSession } from '@/api/documents'
import { DocumentSession as Session } from '@/api/documents'
import type { Locale } from '@/utilities/localization'
import { formatString } from '@/utilities/strings'
import { open, save as saveFileDialog } from '@tauri-apps/plugin-dialog'
import type { MessageInstance } from 'antd/es/message/interface'
import { useState } from 'react'
import { DEFAULT_EPF_SCOPE, toMessage } from '../utilities'
import type { EditorData } from './use-editor-session'

/** Параметры хука обмена `.epf`. */
export interface EpfTransferOptions {
	/** Имя файла трака без расширения: имя файла `.epf` по умолчанию. */
	name: string

	/** Открытый документ редактора. */
	data: EditorData | null

	/** Все открытые сессии: изменения импорта синхронизируются по `docId`. */
	sessions: DocumentSession[]

	/** Клиент команд: подменяется в тестах. */
	client: DocumentClient

	/** Запись в архив запрещена: импорт показывает предупреждение архива. */
	readOnly: boolean

	/** Снова показывает окно предупреждения архива. */
	reportChanged(): void

	/** Сообщения antd. */
	message: MessageInstance

	/** Тексты `.epf`: заголовки, кнопки и отчёты. */
	epfTexts: Locale['epf']

	/** Занятость операции: общая с сохранением. */
	setBusy(value: boolean): void

	/** Перечитывает модели всех открытых документов после импорта. */
	refreshAll(): Promise<void>

	/** Добавляет скрытые документы импорта `.epf`. */
	addHiddenImports(added: DocumentSession[]): void
}

/** Состояние и действия обмена `.epf`. */
export interface EpfTransferResult {
	/** Какое действие ждёт подтверждения состава; `null` — диалог закрыт. */
	epfAction: 'import' | 'export' | null

	/** Закрытие диалога состава без операции. */
	setEpfAction(action: 'import' | 'export' | null): void

	/** Выбранные разделы данных. */
	epfScope: EpfScope

	/** Изменение состава разделов. */
	setEpfScope(scope: EpfScope): void

	/** Открывает диалог состава перед системным диалогом файла. */
	openEpf(action: 'import' | 'export'): void

	/** Подтверждение состава: системный диалог файла и операция. */
	confirmEpf(): void
}

/**
 * Ведёт экспорт и импорт параметров `.epf`.
 * @param options Документ, сессии и тексты.
 * @returns Состояние и действия.
 */
export function useEpfTransfer({
	name,
	data,
	sessions,
	client,
	readOnly,
	reportChanged,
	message,
	epfTexts,
	setBusy,
	refreshAll,
	addHiddenImports
}: EpfTransferOptions): EpfTransferResult {
	const [epfAction, setEpfAction] = useState<'import' | 'export' | null>(null)
	const [epfScope, setEpfScope] = useState<EpfScope>({ ...DEFAULT_EPF_SCOPE })

	/** Экспортирует параметры трака в файл `.epf`. */
	async function exportEpf(scope: EpfScope) {
		if (!data) {
			return
		}

		const path = await saveFileDialog({
			defaultPath: `${name}.epf`,
			filters: [{ name: 'EPF', extensions: ['epf'] }]
		})

		if (!path) {
			return
		}

		setBusy(true)

		try {
			const report = await data.session.exportEpf(path, scope)

			message.success(formatString(
				epfTexts.exported,
				'1',
				String(report.attributes),
				String(report.related),
				String(report.addons)
			))
		} catch (reason) {
			message.error(toMessage(reason))
		}

		setBusy(false)
	}

	/** Импортирует параметры в трак и перечитывает модель; файл пишется сохранением. */
	async function importEpf(scope: EpfScope) {
		if (!data) {
			return
		}

		if (readOnly) {
			reportChanged()

			return
		}

		const path = await open({
			multiple: false,
			directory: false,
			filters: [{ name: 'EPF', extensions: ['epf'] }]
		})

		if (typeof path !== 'string') {
			return
		}

		setBusy(true)

		try {
			// Импорт меняет только память: на диск файл попадает обычным сохранением.
			const report = await data.session.importEpf(path, scope, false)
			const known = new Map(sessions.map(session => [session.docId, session]))
			const added: DocumentSession[] = []

			for (const document of report.documents) {
				const info = document.info
				const session = known.get(info.docId)

				if (session) {
					// Сервер импортировал документ: версия в очереди правок устарела.
					session.sync({ revision: info.revision, dirty: info.dirty })

					continue
				}

				const created = new Session(info, client)

				known.set(info.docId, created)
				added.push(created)
			}

			if (added.length > 0) {
				addHiddenImports(added)
			}

			await refreshAll()
			message.success(formatString(
				epfTexts.imported,
				'1',
				String(report.attributes),
				String(report.related),
				String(report.addons),
				String(report.actions)
			))

			if (report.missingRelated > 0) {
				message.warning(formatString(epfTexts.missingRelated, String(report.missingRelated)))
			}

			if (report.missingAddons > 0) {
				message.warning(formatString(epfTexts.missingAddons, String(report.missingAddons)))
			}
		} catch (reason) {
			if (isArchiveChanged(reason)) {
				reportChanged()
			} else {
				message.error(toMessage(reason))
			}
		}

		setBusy(false)
	}

	/** Открывает диалог состава `.epf` перед системным диалогом файла. */
	function openEpf(action: 'import' | 'export') {
		// Импорт в режиме чтения сразу показывает, что запись в архив запрещена.
		if (action === 'import' && readOnly) {
			reportChanged()

			return
		}

		setEpfScope({ ...DEFAULT_EPF_SCOPE })
		setEpfAction(action)
	}

	/** Подтверждение состава: системный диалог файла и операция. */
	function confirmEpf() {
		const action = epfAction
		const scope = epfScope

		setEpfAction(null)

		if (action === 'export') {
			void exportEpf(scope)
		} else if (action === 'import') {
			void importEpf(scope)
		}
	}

	return { epfAction, setEpfAction, epfScope, setEpfScope, openEpf, confirmEpf }
}
