/**
 * Значения по умолчанию и сброс параметров редактора.
 *
 * Выгрузка умолчаний нужна подсказкам и сбросу отдельных полей; сам сброс
 * меняет только память, поэтому метка «изменён» снимается сразу, если сброс
 * полный, а после сохранения — повторно.
 */

import { loadAddons } from '@/api/addons'
import type { ActionResetReport, DefaultValue, DefaultsReport } from '@/api/bindings'
import type { DocumentClient, DocumentSession } from '@/api/documents'
import { DocumentSession as Session } from '@/api/documents'
import { unmarkEdited } from '@/api/lists'
import type { Locale } from '@/utilities/localization'
import { formatString } from '@/utilities/strings'
import type { MessageInstance } from 'antd/es/message/interface'
import { useEffect, useState } from 'react'
import { hasModelActions } from '../components/actions'
import type { DefaultsStore, DocumentDefaults } from '../components/defaults'
import type { ResetScope } from '../components/reset-dialog'
import { DEFAULT_RESET_SCOPE, toMessage } from '../utilities'
import type { EditorData } from './use-editor-session'
import type { PendingUnmark } from './use-save-flow'

/** Параметры хука значений по умолчанию. */
export interface DefaultsOptions {
	/** Вид документа: у прицепа нет действий. */
	kind: 'truck' | 'trailer'

	/** Открытый документ редактора. */
	data: EditorData | null

	/** Скрытые аддоны: открыты только для сброса. */
	hiddenAddons: DocumentSession[]

	/** Запоминает скрытые аддоны. */
	setHiddenAddons(opened: DocumentSession[]): void

	/** Клиент команд: подменяется в тестах. */
	client: DocumentClient

	/** Сообщения antd. */
	message: MessageInstance

	/** Тексты экрана: отчёты о сбросе и снятии метки. */
	texts: Locale['editor']

	/** Перечитывает модели всех открытых документов после сброса. */
	refreshAll(): Promise<void>

	/** Закрывает окно внешних изменений: сброс меняет документы. */
	resetExternal(): void

	/** Запоминает метку «изменён» после полного сброса. */
	rememberUnmark(pending: PendingUnmark | null): void
}

/** Состояние и действия сброса. */
export interface DefaultsResult {
	/** Значения по умолчанию: `docId` → значения документа. */
	defaults: DefaultsStore

	/** Окно сброса открыто. */
	resetOpen: boolean

	/** Открытие и закрытие окна сброса. */
	setResetOpen(open: boolean): void

	/** Выбранные области сброса. */
	resetScope: ResetScope

	/** Изменение выбранных областей. */
	setResetScope(scope: ResetScope): void

	/** Идёт сброс: кнопка подтверждения показывает загрузку. */
	resetBusy: boolean

	/** Открывает диалог сброса: по умолчанию включены все доступные области. */
	openReset(): void

	/** Сбрасывает выбранные области, перечитывает модели и снимает метку при полном сбросе. */
	confirmReset(): Promise<void>
}

/**
 * Загружает умолчания открытых документов и ведёт сброс параметров.
 * @param options Документ, сессии и тексты.
 * @returns Состояние и действия.
 */
export function useDefaults({
	kind,
	data,
	hiddenAddons,
	setHiddenAddons,
	client,
	message,
	texts,
	refreshAll,
	resetExternal,
	rememberUnmark
}: DefaultsOptions): DefaultsResult {
	const [defaults, setDefaults] = useState<DefaultsStore>({})
	const [resetOpen, setResetOpen] = useState(false)
	const [resetScope, setResetScope] = useState<ResetScope>({ ...DEFAULT_RESET_SCOPE })
	const [resetBusy, setResetBusy] = useState(false)
	const docId = data?.session.docId ?? null

	// Смена документа: состояние диалогов прежнего документа не действует.
	useEffect(() => {
		// oxlint-disable-next-line react/set-state-in-effect
		setResetOpen(false)
	}, [docId])

	// Значения по умолчанию нужны для подсказок и сброса отдельных полей.
	useEffect(() => {
		if (!data) {
			return
		}

		let cancelled = false
		const opened = [
			data.session,
			...data.related.map(item => item.session),
			...data.addons.map(item => item.session)
		]

		void Promise.allSettled(opened.map(async session => (
			[session.docId, toDefaultsStore(await session.readDefaults())] as const
		)))
			.then(results => {
				if (cancelled) {
					return
				}

				// Один недоступный файл не должен лишать остальные поля подсказок.
				const entries = results.flatMap(result => (
					result.status === 'fulfilled' ? [result.value] : []
				))

				setDefaults(Object.fromEntries(entries) as DefaultsStore)
			})

		return () => {
			cancelled = true
		}
	}, [data])

	/** Открывает диалог сброса: по умолчанию включены все доступные области. */
	function openReset() {
		// Недоступные области не отмечаются заранее: для прицепа нет действий,
		// а сбрасывать связанные документы без них нечего.
		setResetScope({
			...DEFAULT_RESET_SCOPE,
			related: Boolean(data && data.related.length > 0),
			actions: kind !== 'trailer'
		})
		setResetOpen(true)
	}

	/** Сбрасывает все устанавливаемые аддоны трака, включая неоткрытые. */
	async function resetAllAddons(current: EditorData): Promise<DefaultsReport[]> {
		const addons = (await loadAddons(current.session.name, current.session.modName))
			.filter(addon => addon.installed)
		const hidden = [...hiddenAddons]
		const opened = new Set([
			...current.addons.map(item => item.addon.path),
			...hidden.map(session => session.path)
		])
		const added: DocumentSession[] = []

		for (const addon of addons) {
			if (opened.has(addon.path)) {
				continue
			}

			try {
				const session = await Session.openAt(addon.path, client)

				hidden.push(session)
				added.push(session)
				opened.add(addon.path)
			} catch (reason) {
				// Ошибка открытия одного аддона не отменяет остальные.
				message.error(toMessage(reason))
			}
		}

		if (added.length > 0) {
			setHiddenAddons(hidden)
		}

		const reports: DefaultsReport[] = []

		for (const session of [...current.addons.map(item => item.session), ...hidden]) {
			reports.push(await session.resetDefaults())
		}

		// Документы без умолчаний не стали изменёнными: держать их открытыми незачем.
		const idle = hidden.filter(session => !session.dirty)

		if (idle.length > 0) {
			await Promise.all(idle.map(session => session.close(true).catch(() => false)))
			setHiddenAddons(hidden.filter(session => !idle.includes(session)))
		}

		return reports
	}

	/** Полный сброс: значения и действия восстановлены, метку «изменён» можно снять. */
	function isFullReset(
		current: EditorData,
		scope: ResetScope,
		main: DefaultsReport | null,
		actions: ActionResetReport | null
	): boolean {
		if (!scope.main || !main?.authoritative) {
			return false
		}

		if (kind === 'trailer') {
			return true
		}

		if (!scope.actions || !actions) {
			return false
		}

		// Снимок есть и сброс прошёл без пропусков либо действий в модели нет.
		return (actions.hasBaseline && actions.skipped.length === 0) || !hasModelActions(current.truck)
	}

	/** Сбрасывает выбранные области, перечитывает модели и снимает метку при полном сбросе. */
	async function confirmReset() {
		if (!data || resetBusy) {
			return
		}

		const current = data
		const scope = resetScope
		const documents: DefaultsReport[] = []
		let main: DefaultsReport | null = null
		let actions: ActionResetReport | null = null
		let addons: DefaultsReport[] = []

		setResetBusy(true)
		resetExternal()

		try {
			if (scope.actions && kind !== 'trailer') {
				try {
					actions = await current.session.resetActions()
				} catch (reason) {
					message.error(toMessage(reason))
				}
			}

			try {
				if (scope.main) {
					main = await current.session.resetDefaults()

					documents.push(main)
				}

				if (scope.related) {
					for (const item of current.related) {
						documents.push(await item.session.resetDefaults())
					}
				}

				if (scope.addons) {
					addons = await resetAllAddons(current)
				}
			} catch (reason) {
				message.error(toMessage(reason))
			}

			// Сброс меняет связанные документы и аддоны: их модели перечитываются,
			// иначе открытые группы показывали бы прежние значения.
			await refreshAll()
		} catch (reason) {
			message.error(toMessage(reason))
		}

		if (isFullReset(current, scope, main, actions)) {
			const pending = { name: current.session.name, revision: current.session.revision }

			rememberUnmark(pending)

			try {
				await unmarkEdited(pending.name)
			} catch (reason) {
				message.warning(formatString(texts.resetUnmarkFailed, toMessage(reason)))
			}
		}

		showResetMessages(documents, addons, actions)

		setResetBusy(false)
		setResetOpen(false)
	}

	/** Сообщает сумму сброшенных полей, число действий и документы без умолчаний. */
	function showResetMessages(
		documents: DefaultsReport[],
		addons: DefaultsReport[],
		actions: ActionResetReport | null
	): void {
		const reports = [...documents, ...addons]
		const changed = reports.reduce((sum, report) => sum + report.changed, 0)
		const missing = documents.filter(report => report.total === 0).length
		const addonsMissing = addons.filter(report => report.total === 0).length

		if (reports.length > 0) {
			if (changed > 0) {
				message.success(formatString(texts.resetCount, String(changed)))
			} else if (reports.every(report => report.total === 0)) {
				message.warning(texts.resetEmpty)
			} else {
				message.info(texts.resetAlready)
			}
		}

		if (changed > 0 && missing > 0) {
			message.warning(formatString(texts.resetMissing, String(missing)))
		}

		if (changed > 0 && addonsMissing > 0) {
			message.warning(formatString(texts.resetAddonsMissing, String(addonsMissing)))
		}

		if (!actions) {
			return
		}

		if (!actions.hasBaseline) {
			message.warning(texts.resetBaselineMissing)
		}

		if (actions.changed > 0) {
			message.success(formatString(texts.resetActionsCount, String(actions.changed)))
		}

		if (actions.skipped.length > 0) {
			message.warning(formatString(texts.resetActionsSkipped, String(actions.skipped.length)))
		}
	}

	return { defaults, resetOpen, setResetOpen, resetScope, setResetScope, resetBusy, openReset, confirmReset }
}

/** Раскладывает плоский список значений в карту selector → имя → значение. */
function toDefaultsStore(values: DefaultValue[]): DocumentDefaults {
	const store: DocumentDefaults = {}

	for (const value of values) {
		const selector = store[value.selector] ?? {}

		selector[value.name] = value.value
		store[value.selector] = selector
	}

	return store
}
