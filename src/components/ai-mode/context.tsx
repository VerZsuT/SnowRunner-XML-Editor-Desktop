import type { AiExitReportDto, AiSetupDto, AiStatusDto } from '@/api/ai'
import { aiApprove, aiDeny, aiEnter, aiExit, aiRevoke, aiSetup, aiStatus } from '@/api/ai'
import { errorMessage } from '@/api/errors'
import { useConfig } from '@/config'
import { LOCALES } from '@/utilities/localization'
import { formatString } from '@/utilities/strings'
import { App as AntApp } from 'antd'
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react'
import type { ReactNode } from 'react'
import { copyConfigJson } from './clients'

/** Период опроса статуса: запрос доступа приходит от агента в любой момент. */
export const AI_POLL_MS = 1000

/** Открытый диалог режима AI. */
export type AiDialog = 'enter' | 'exit' | null

/** Клиент команд режима AI: подменяется в тестах. */
export interface AiModeClient {
	/** Текущий статус режима и MCP. */
	status(): Promise<AiStatusDto>

	/** Вход в режим AI: бэкап и право записи. */
	enter(): Promise<AiStatusDto>

	/** Выход: сохранить (`true`) или отменить несохранённые правки. */
	exit(saveDirty: boolean): Promise<AiExitReportDto>

	/** Данные подключения MCP-клиента. */
	setup(): Promise<AiSetupDto>

	/** Отклонить ожидающий запрос агента. */
	deny(): Promise<AiStatusDto>

	/** Разрешить ожидающий запрос агента. */
	approve(remember: boolean | null): Promise<AiStatusDto>

	/** Отозвать разрешение на записи архива. */
	revoke(mode: string, archiveName: string | null): Promise<AiStatusDto>

	/** Скопировать текст в буфер обмена. */
	copy(text: string): Promise<void>
}

/** Клиент команд ядра. */
export const aiModeClient: AiModeClient = {
	status: aiStatus,
	enter: aiEnter,
	exit: aiExit,
	setup: aiSetup,
	deny: aiDeny,
	approve: aiApprove,
	revoke: aiRevoke,
	copy: text => navigator.clipboard.writeText(text)
}

/** Состояние режима AI для интерфейса. */
export interface AiModeValue {
	/** Последний статус; `null` — ещё не прочитан или недоступен. */
	status: AiStatusDto | null

	/** Данные подключения MCP-клиента; `null` — ещё не загружены. */
	setup: AiSetupDto | null

	/** Ошибка чтения данных подключения. */
	setupError: string | null

	/** Текст ошибки последней команды. */
	error: string | null

	/** Команда выполняется. */
	busy: boolean

	/** Модалка «Режим AI» открыта. */
	modalOpen: boolean

	/** Открытый диалог. */
	dialog: AiDialog

	/** Открыть модалку и обновить статус. */
	openModal(): void

	/** Закрыть модалку. */
	closeModal(): void

	/** Открыть настройки программы. */
	openSettings(): void

	/** Скопировать JSON конфигурации Claude Desktop. */
	copyConfig(): void

	/** Скопировать произвольный текст (конфигурацию клиента). */
	copyText(text: string): void

	/** Показать диалог входа. */
	requestEnter(): void

	/** Показать диалог выхода или выйти сразу, если сохранять нечего. */
	requestExit(): void

	/** Подтвердить вход. */
	confirmEnter(): void

	/** Выйти с сохранением или отменой правок. */
	confirmExit(saveDirty: boolean): void

	/** Отменить диалог. */
	closeDialog(): void

	/** Разрешить ожидающий запрос агента. */
	allowPending(remember?: boolean): void

	/** Отклонить ожидающий запрос агента. */
	denyPending(): void

	/** Отозвать разрешение на записи архива. */
	revoke(mode: string, archiveName: string | null): void

	/** Перечитать статус. */
	refresh(): void
}

/** Значение по умолчанию: компоненты работают и без провайдера (например, меню в тестах). */
const FALLBACK: AiModeValue = {
	status: null,
	setup: null,
	setupError: null,
	error: null,
	busy: false,
	modalOpen: false,
	dialog: null,
	openModal: () => {},
	closeModal: () => {},
	openSettings: () => {},
	copyConfig: () => {},
	copyText: () => {},
	requestEnter: () => {},
	requestExit: () => {},
	confirmEnter: () => {},
	confirmExit: () => {},
	closeDialog: () => {},
	allowPending: () => {},
	denyPending: () => {},
	revoke: () => {},
	refresh: () => {}
}

const AiModeContext = createContext<AiModeValue>(FALLBACK)

/** Состояние режима AI. */
export function useAiMode(): AiModeValue {
	return useContext(AiModeContext)
}

/** Параметры провайдера. */
export interface AiModeProviderProps {
	/** Содержимое приложения. */
	children: ReactNode

	/** Клиент команд: подменяется в тестах. */
	client?: AiModeClient

	/** Открыть окно настроек программы. */
	onOpenSettings?(): void

	/** Выход из режима завершён: списки перечитываются. */
	onFilesChanged?(): void
}

/**
 * Состояние режима AI и MCP.
 *
 * Опрос `ai_status` идёт раз в секунду постоянно (план 14, §9.4): запрос доступа
 * агента приходит без действий пользователя. После собственных команд статус
 * обновляется сразу; выход увеличивает счётчик перечитывания списков через
 * {@link AiModeProviderProps.onFilesChanged}.
 */
export function AiModeProvider({
	children,
	client = aiModeClient,
	onOpenSettings,
	onFilesChanged
}: AiModeProviderProps) {
	const config = useConfig()
	const texts = LOCALES[config.lang].ai
	const { message } = AntApp.useApp()
	const [status, setStatus] = useState<AiStatusDto | null>(null)
	const [setup, setSetup] = useState<AiSetupDto | null>(null)
	const [setupError, setSetupError] = useState<string | null>(null)
	const [error, setError] = useState<string | null>(null)
	const [busy, setBusy] = useState(false)
	const [modalOpen, setModalOpen] = useState(false)
	const [dialog, setDialog] = useState<AiDialog>(null)
	const setupLoading = useRef(false)

	const refresh = useCallback(() => {
		void client.status().then(
			next => setStatus(next),
			() => {
				// Ошибка опроса не должна перекрывать интерфейс: статус остаётся прежним.
			}
		)
	}, [client])

	// Опрос идёт всё время, пока живёт провайдер: запрос доступа агента приходит
	// без действий пользователя, когда модалка закрыта и режим ещё не активен
	// (план 14, §9.4). `ai_status` не читает архив и дёшев для опроса.
	useEffect(() => {
		refresh()

		let cancelled = false
		const timer = setInterval(() => {
			void client.status().then(
				next => {
					if (!cancelled) {
						setStatus(next)
					}
				},
				() => {
					// Следующий тик повторит опрос.
				}
			)
		}, AI_POLL_MS)

		return () => {
			cancelled = true
			clearInterval(timer)
		}
	}, [client, refresh])

	useEffect(() => {
		if (!modalOpen || setup !== null || setupLoading.current) {
			return
		}

		setupLoading.current = true
		void client.setup().then(
			next => {
				setSetup(next)
				setSetupError(null)
			},
			reason => setSetupError(errorMessage(reason))
		)
	}, [client, modalOpen, setup])

	const closeDialog = useCallback(() => {
		setDialog(null)
		setError(null)
	}, [])

	const confirmEnter = useCallback(() => {
		setBusy(true)
		setError(null)

		void client.enter().then(
			next => {
				setStatus(next)
				setDialog(null)
				setBusy(false)
			},
			reason => {
				setError(errorMessage(reason))
				setBusy(false)
			}
		)
	}, [client])

	const confirmExit = useCallback((saveDirty: boolean) => {
		setBusy(true)
		setError(null)

		void client.exit(saveDirty).then(
			report => {
				setBusy(false)
				setDialog(null)
				refresh()
				onFilesChanged?.()

				if (report.discarded > 0) {
					message.info(formatString(
						texts.exitDone,
						String(report.saved.length),
						String(report.discarded)
					))
				} else {
					message.success(formatString(
						texts.exitDone,
						String(report.saved.length),
						String(report.discarded)
					))
				}
			},
			reason => {
				setBusy(false)
				setError(errorMessage(reason))
				// Режим мог сняться до ошибки сохранения: статус нужно перечитать.
				refresh()
			}
		)
	}, [client, message, onFilesChanged, refresh, texts])

	const copyText = useCallback((text: string) => {
		void client.copy(text).then(
			() => message.success(texts.copied),
			reason => message.error(errorMessage(reason))
		)
	}, [client, message, texts])

	const value = useMemo<AiModeValue>(() => ({
		status,
		setup,
		setupError,
		error,
		busy,
		modalOpen,
		dialog,
		openModal: () => {
			setError(null)
			setModalOpen(true)
			refresh()
		},
		closeModal: () => setModalOpen(false),
		openSettings: () => onOpenSettings?.(),
		copyConfig: () => {
			void (setup ? Promise.resolve(setup) : client.setup()).then(
				next => {
					setSetup(next)
					setSetupError(null)
					copyText(copyConfigJson(next))
				},
				reason => message.error(errorMessage(reason))
			)
		},
		copyText,
		requestEnter: () => {
			setError(null)
			setDialog('enter')
		},
		requestExit: () => {
			if (status !== null && status.dirty.length > 0) {
				setError(null)
				setDialog('exit')

				return
			}

			confirmExit(true)
		},
		confirmEnter,
		confirmExit,
		closeDialog,
		allowPending: (remember = false) => {
			if (status === null || status.pending === null) {
				return
			}

			// Запрос режима AI принимает только вход; доступ к записям — ai_approve.
			if (status.pending.kind === 'mode') {
				confirmEnter()

				return
			}

			setBusy(true)
			setError(null)

			void client.approve(remember).then(
				next => {
					setStatus(next)
					setBusy(false)
				},
				reason => {
					setError(errorMessage(reason))
					setBusy(false)
				}
			)
		},
		denyPending: () => {
			setBusy(true)
			setError(null)

			void client.deny().then(
				next => {
					setStatus(next)
					setBusy(false)
				},
				reason => {
					setError(errorMessage(reason))
					setBusy(false)
				}
			)
		},
		revoke: (mode, archiveName) => {
			void client.revoke(mode, archiveName).then(
				next => setStatus(next),
				reason => message.error(errorMessage(reason))
			)
		},
		refresh
	}), [
		busy,
		client,
		closeDialog,
		confirmEnter,
		confirmExit,
		copyText,
		dialog,
		error,
		message,
		modalOpen,
		onOpenSettings,
		refresh,
		setup,
		setupError,
		status
	])

	return (
		<AiModeContext.Provider value={value}>
			{children}
		</AiModeContext.Provider>
	)
}
