/**
 * Сохранение документов редактора: окно прогресса, снятие метки «изменён»
 * после полного сброса и закрытие страницы.
 *
 * Показ окна сохранения и запись файлов — один сценарий: сообщение об успехе
 * показывается после закрытия скрытых документов, а окно живёт не меньше
 * {@link SAVE_MODAL_MIN_MS}, чтобы короткая запись не мигала.
 */

import { isArchiveChanged, isConflict } from '@/api/archive'
import type { DocumentClient, DocumentSession } from '@/api/documents'
import { unmarkEdited } from '@/api/lists'
import { describeProgress } from '@/api/operations'
import type { UseOperationProgressResult } from '@/components/operation-progress'
import { useOperationProgress } from '@/components/operation-progress'
import type { Locale } from '@/utilities/localization'
import { formatString } from '@/utilities/strings'
import { waitMinimum } from '@/utilities/timing'
import type { MessageInstance } from 'antd/es/message/interface'
import type { HookAPI } from 'antd/es/modal/useModal'
import { useEffect, useRef, useState } from 'react'
import { SAVE_MODAL_MIN_MS, toMessage } from '../utilities'
import type { EditorData } from './use-editor-session'

/** Метка «изменён», снятая при полном сбросе: после сохранения снимаем повторно. */
export interface PendingUnmark {
	/** Имя файла трака без расширения. */
	name: string

	/** Версия документа на момент сброса. */
	revision: number
}

/** Параметры хука сохранения. */
export interface SaveFlowOptions {
	/** Клиент команд: подменяется в тестах. */
	client: DocumentClient

	/** Открытый документ редактора. */
	data: EditorData | null

	/** Все открытые сессии: основной документ, связанные, аддоны и скрытые. */
	sessions: DocumentSession[]

	/** Запись в архив запрещена: показывается предупреждение архива. */
	readOnly: boolean

	/** Снова показывает окно предупреждения архива. */
	reportChanged(): void

	/** Сообщения antd. */
	message: MessageInstance

	/** Окна подтверждения antd. */
	modal: HookAPI

	/** Тексты операций: название сохранения и отмена. */
	operations: Locale['operations']

	/** Тексты экрана: подтверждение выхода с несохранёнными правками. */
	texts: Locale['editor']

	/** Файл перечитан извне: сохранение должно пересобрать архив. */
	externalDirty: boolean

	/** Закрывает окно внешних изменений перед сохранением. */
	resetExternal(): void

	/** Архив пересобран: флаг внешнего перечитывания снимается. */
	markExternalSaved(): void

	/** Закрывает скрытые аддоны, не записывая файлы. */
	closeHiddenAddons(): Promise<void>

	/** Закрывает скрытые после импорта документы, не записывая файлы. */
	closeHiddenImports(): Promise<void>

	/** Закрывает все открытые документы редактора. */
	closeAll(): Promise<void>

	/** Вернуться к списку. */
	onBack(): void

	/** Файлы сохранены: списки должны перечитать имена и метки. */
	onSaved?(): void
}

/** Состояние и действия сохранения. */
export interface SaveFlowResult {
	/** Идёт операция: кнопки редактора показывают загрузку. */
	busy: boolean

	/** Управление занятостью: обмен `.epf` идёт под той же операцией. */
	setBusy(value: boolean): void

	/** Идёт сохранение: показывается окно прогресса. */
	saving: boolean

	/** Есть несохранённые правки или непересобранный после внешней правки архив. */
	dirty: boolean

	/** Прогресс операции сохранения. */
	saveProgress: UseOperationProgressResult

	/** Текст под шкалой окна сохранения. */
	progressText: string

	/** Запоминает метку «изменён» после полного сброса. */
	rememberUnmark(pending: PendingUnmark | null): void

	/** Сохраняет все документы и пересобирает архив. */
	save(): Promise<void>

	/** Закрывает документы без записи файлов и выходит к списку. */
	close(): Promise<void>

	/** Выход к списку: с несохранёнными правками спрашивает подтверждение. */
	back(): void
}

/**
 * Ведёт сохранение всех открытых документов и выход из редактора.
 * @param options Клиент, сессии, тексты и закрытие документов.
 * @returns Состояние и действия.
 */
export function useSaveFlow({
	client,
	data,
	sessions,
	readOnly,
	reportChanged,
	message,
	modal,
	operations,
	texts,
	externalDirty,
	resetExternal,
	markExternalSaved,
	closeHiddenAddons,
	closeHiddenImports,
	closeAll,
	onBack,
	onSaved
}: SaveFlowOptions): SaveFlowResult {
	const [busy, setBusy] = useState(false)
	const [saving, setSaving] = useState(false)
	const saveProgress = useOperationProgress(['saveDocuments'])
	// Метка «изменён» снята после полного сброса: после сохранения снимаем повторно.
	const pendingUnmark = useRef<PendingUnmark | null>(null)
	// Сценарий сохранения живёт дольше ответа команды: к моменту закрытия окна
	// компонент может быть уже размонтирован (переход к списку, выход), и тогда
	// обновлять состояние нельзя.
	const mounted = useRef(true)
	const docId = data?.session.docId ?? null

	useEffect(() => {
		mounted.current = true

		return () => {
			mounted.current = false
		}
	}, [])

	// Смена документа: метка прежнего файла больше не действует.
	useEffect(() => {
		pendingUnmark.current = null
	}, [docId])

	/** Запоминает метку «изменён» после полного сброса. */
	function rememberUnmark(pending: PendingUnmark | null) {
		pendingUnmark.current = pending
	}

	const dirty = externalDirty || sessions.some(session => session.dirty)
	const progressText = saveProgress.progress
		? describeProgress(saveProgress.progress, operations)
		: operations.archive

	async function save() {
		// Клик по сохранению в режиме чтения снова показывает окно, а не пишет файлы.
		if (readOnly) {
			reportChanged()

			return
		}

		resetExternal()
		const started = Date.now()

		setBusy(true)
		setSaving(true)
		saveProgress.reset()

		try {
			// force=true важен и для повтора после ошибки пересборки архива:
			// документы уже записаны, dirty в Rust снят, и обычный saveAll
			// не стал бы пересобирать архив.
			const saved = await client.saveAll(true)

			// saveAll сохраняет документы в Rust, минуя сессии: без этого
			// звёздочка несохранённых правок осталась бы после записи.
			for (const session of sessions) {
				const item = saved.find(entry => entry.docId === session.docId)

				if (item) {
					session.markSaved(item.revision)
				}
			}

			// Архив пересобран: внешняя правка, перечитанная с диска, в нём.
			markExternalSaved()

			// Скрытые аддоны уже в архиве: держать их открытыми незачем.
			await closeHiddenAddons()
			// Изменённые импортом скрытые документы тоже записаны в архив.
			await closeHiddenImports()

			// Сохранение снова помечает трак изменённым: метку снимаем повторно,
			// если документ не правили с момента полного сброса.
			const pending = pendingUnmark.current
			const main = data?.session

			pendingUnmark.current = null

			if (
				pending
				&& main
				&& pending.revision === main.revision
				&& saved.some(entry => entry.docId === main.docId)
			) {
				await unmarkEdited(pending.name).catch(reason => {
					message.warning(formatString(texts.resetUnmarkFailed, toMessage(reason)))
				})
			}

			message.success(texts.saved)
			onSaved?.()
		} catch (reason) {
			if (isArchiveChanged(reason)) {
				void closeHiddenAddons()
				reportChanged()
			} else if (isConflict(reason)) {
				message.warning(operations.busy)
			} else {
				message.error(toMessage(reason))
			}
		}

		// Короткая запись не должна мигать окном: сообщение уже показано.
		await waitMinimum(started, SAVE_MODAL_MIN_MS)

		if (!mounted.current) {
			return
		}

		setBusy(false)
		setSaving(false)
	}

	/** Закрывает документы без записи файлов и выходит к списку. */
	async function close() {
		resetExternal()
		await closeAll()
		pendingUnmark.current = null
		onBack()
	}

	function back() {
		if (!dirty) {
			void close()

			return
		}

		modal.confirm({
			title: texts.discardConfirm,
			okText: texts.close,
			cancelText: texts.cancel,
			onOk: close
		})
	}

	return {
		busy,
		setBusy,
		saving,
		dirty,
		saveProgress,
		progressText,
		rememberUnmark,
		save,
		close,
		back
	}
}
