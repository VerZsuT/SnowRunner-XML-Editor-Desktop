import type { OperationKind, OperationProgress } from './bindings'
import { commands, events } from './bindings'
import { call } from './invoke'
import { formatString } from '@/utilities/strings'

export type { OperationKind, OperationProgress }

/** Тексты прогресса: секция `operations` локали. */
export interface OperationTexts {
	/** Заголовок окна. */
	title: string

	/** Название операции. */
	unpack: string
	refresh: string
	update: string
	save: string
	importEpf: string
	exportEpf: string
	sync: string
	recovery: string

	/** «Сборка архива…»: объём неизвестен. */
	archive: string

	/** Шаблон счётчика «{} из {}». */
	files: string

	/** Подпись кнопки отмены. */
	cancel: string

	/** Операция отменена. */
	cancelled: string

	/** Другая операция уже выполняется. */
	busy: string
}

/** Подписка на прогресс длительных операций. */
export function onOperationProgress(
	handler: (progress: OperationProgress) => void
): Promise<() => void> {
	return events.operationProgress.listen(event => handler(event.payload))
}

/** Отмена идущей операции; `false` — отменять нечего. */
export function cancelOperation(): Promise<boolean> {
	return commands.cancelOperation()
}

/** Название операции по её виду. */
export function operationTitle(kind: OperationKind, texts: OperationTexts): string {
	switch (kind) {
		case 'unpack':
			return texts.unpack
		case 'refresh':
			return texts.refresh
		case 'updateArchive':
			return texts.update
		case 'saveDocuments':
			return texts.save
		case 'importEpf':
			return texts.importEpf
		case 'exportEpf':
			return texts.exportEpf
		case 'syncMods':
			return texts.sync
		case 'recovery':
			return texts.recovery
		case 'restore':
			return texts.title
		case 'legacyImport':
			return texts.title
		// Скан .epf не показывает окно прогресса: операция нужна только для
		// взаимного исключения с импортом. Ветка обязательна для exhaustive switch.
		case 'scanEpf':
			return texts.importEpf
	}
}

/**
 * Текст прогресса: имя файла, счётчик или «Сборка архива…».
 *
 * Счётчик показывается, пока объём известен; без объёма остаётся только имя
 * файла, а без файла — сообщение о сборке архива.
 */
export function describeProgress(
	progress: OperationProgress,
	texts: OperationTexts
): string {
	const counter = progress.total > 0
		? formatString(texts.files, String(progress.current), String(progress.total))
		: null

	if (progress.file) {
		return counter ? `${counter}: ${progress.file}` : progress.file
	}

	return counter ?? texts.archive
}
