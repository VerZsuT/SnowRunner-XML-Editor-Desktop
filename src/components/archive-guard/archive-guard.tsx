import type { ArchiveState, ArchiveStatusDto, RefreshResultDto } from '@/api/archive'
import { archiveStatus, onArchiveStatusChanged, refreshArchive } from '@/api/archive'
import { errorMessage } from '@/api/errors'
import { cancelOperation, describeProgress } from '@/api/operations'
import { OperationProgressModal, useOperationProgress } from '@/components/operation-progress'
import { useConfig } from '@/config'
import { LOCALES } from '@/utilities/localization'
import { Alert, App as AntApp, Button, Modal, Space } from 'antd'
import { createContext, useCallback, useContext, useEffect, useMemo, useState } from 'react'
import type { ReactNode } from 'react'

/** Клиент состояния архива: подменяется в тестах. */
export interface ArchiveGuardClient {
	/** Текущее состояние архива. */
	status(): Promise<ArchiveStatusDto>

	/** Перечитывает архив; старый `mainTemp` уходит в `previous_initial`. */
	refresh(): Promise<RefreshResultDto>

	/** Подписка на изменение состояния. */
	subscribe(handler: (state: ArchiveState) => void): Promise<() => void>

	/** Перезагружает интерфейс после перечитывания архива. */
	reload(): void
}

/** Клиент команд ядра. */
export const archiveGuardClient: ArchiveGuardClient = {
	status: archiveStatus,
	refresh: refreshArchive,
	subscribe: onArchiveStatusChanged,
	reload: () => window.location.reload()
}

/** Состояние защиты архива. */
export interface ArchiveGuardValue {
	/** Текущее состояние; `null` — архив ещё не выбран или не проверен. */
	state: ArchiveState | null

	/** Полный статус архива: для предупреждений окна целостности и восстановления. */
	status: ArchiveStatusDto | null

	/** Запись в основной архив запрещена: архив изменён или не проверен. */
	readOnly: boolean

	/** Показывает окно предупреждения снова. */
	reportChanged(): void

	/** Перечитывает статус архива: отпечаток и наличие копии `previous_initial`. */
	refreshStatus(): void
}

/** Значение по умолчанию: компоненты и тесты работают без провайдера. */
const FALLBACK: ArchiveGuardValue = {
	state: null,
	status: null,
	readOnly: false,
	reportChanged: () => {},
	refreshStatus: () => {}
}

const ArchiveGuardContext = createContext<ArchiveGuardValue>(FALLBACK)

/** Состояние защиты архива. */
export function useArchiveGuard(): ArchiveGuardValue {
	return useContext(ArchiveGuardContext)
}

/**
 * Баннер о занятом архиве.
 *
 * Пока SnowRunner (или другой процесс) держит `initial.pak`, сохранение
 * невозможно: изменения копятся в памяти и попадут в архив после закрытия игры.
 * Баннер стоит под меню, чтобы предупреждение было видно на любом экране.
 */
export function ArchiveLockedBanner() {
	const { status } = useArchiveGuard()
	const config = useConfig()
	const texts = LOCALES[config.lang].ai

	if (status === null || (status.writable && !status.gameRunning)) {
		return null
	}

	return (
		<Alert
			className="archive-locked"
			type="warning"
			showIcon
			title={texts.gameRunning}
		/>
	)
}

/** Параметры провайдера. */
export interface ArchiveGuardProviderProps {
	/** Содержимое приложения. */
	children: ReactNode

	/** Клиент команд: подменяется в тестах. */
	client?: ArchiveGuardClient

	/**
	 * Файлы игры распакованы. До этого проверять нечего: первоначальная настройка
	 * ещё только создаёт `mainTemp` и отпечаток.
	 */
	ready?: boolean
}

/**
 * Следит за целостностью архива и блокирует запись в изменившийся архив.
 *
 * Окно видно, пока состояние `changed`/`unknown` и пользователь не нажал
 * «Отмена»: режим чтения сохраняется, а сохранение в редакторе снова покажет окно.
 */
export function ArchiveGuardProvider({
	children,
	client = archiveGuardClient,
	ready = true
}: ArchiveGuardProviderProps) {
	const config = useConfig()
	const { message } = AntApp.useApp()
	const texts = LOCALES[config.lang].archive
	const operations = LOCALES[config.lang].operations
	// Перечитывание может идти минутами: окно прогресса показывает счётчик файлов,
	// иначе остаётся только крутилка на кнопке.
	const progress = useOperationProgress(['refresh'])
	const initialPath = config.initialPath
	const [state, setState] = useState<ArchiveState | null>(null)
	const [status, setStatus] = useState<ArchiveStatusDto | null>(null)
	const [dismissed, setDismissed] = useState(false)
	const [refreshing, setRefreshing] = useState(false)
	const [error, setError] = useState<string | null>(null)

	/** Перечитывает статус: состояние и полный DTO для предупреждений. */
	const refreshStatus = useCallback(() => {
		if (!initialPath) {
			return
		}

		void client.status().then(
			next => {
				setStatus(next)
				setState(next.state)
				setDismissed(false)
			},
			() => {
				// Ошибка проверки трактуется как неизвестное состояние: запись запрещена.
				setStatus(null)
				setState('unknown')
				setDismissed(false)
			}
		)
	}, [client, initialPath])

	useEffect(() => {
		if (!initialPath || !ready) {
			return
		}

		refreshStatus()
	}, [initialPath, ready, refreshStatus])

	useEffect(() => {
		let cancelled = false
		let stop: (() => void) | undefined

		void client.subscribe(next => {
			setState(next)
			setStatus(current => current && { ...current, state: next })
			setDismissed(false)
		})
			.then(unsubscribe => {
				if (cancelled) {
					unsubscribe()
				} else {
					stop = unsubscribe
				}
			})
			.catch(() => {
				// Без события состояние обновляется только при старте и по клику.
			})

		return () => {
			cancelled = true
			stop?.()
		}
	}, [client])

	const reportChanged = useCallback(() => {
		setDismissed(false)
		refreshStatus()
	}, [refreshStatus])

	async function refresh() {
		setRefreshing(true)
		setError(null)
		progress.reset()

		try {
			const result = await client.refresh()

			// Отмена оставляет архив прежним: перезагружать окно незачем,
			// но пользователь должен увидеть, что операция прервана.
			if (result.cancelled) {
				message.info(operations.cancelled)
			} else {
				client.reload()
			}
		} catch (reason) {
			setError(errorMessage(reason))
		}

		setRefreshing(false)
	}

	// Без выбранного архива состояние не применяется: старое значение не должно
	// блокировать работу после смены пути или сброса настроек.
	const current = initialPath && ready ? state : null
	const currentStatus = initialPath && ready ? status : null
	const readOnly = current === 'changed' || current === 'unknown'
	const value = useMemo(
		() => ({ state: current, status: currentStatus, readOnly, reportChanged, refreshStatus }),
		[current, currentStatus, readOnly, reportChanged, refreshStatus]
	)
	const unknown = current === 'unknown'

	return (
		<ArchiveGuardContext.Provider value={value}>
			{children}
			{readOnly && !dismissed && (
				<Modal
					open
					title={unknown ? texts.unknownTitle : texts.changedTitle}
					closable={false}
					keyboard={false}
					mask={{ closable: false }}
					footer={(
						<Space>
							<Button disabled={refreshing} onClick={() => setDismissed(true)}>{texts.cancel}</Button>
							<Button type="primary" loading={refreshing} onClick={() => void refresh()}>
								{texts.refresh}
							</Button>
						</Space>
					)}
				>
					<p>{unknown ? texts.unknownText : texts.changedText}</p>
					{currentStatus?.previousInitial && (
						<Alert
							className="archive-previous"
							type="warning"
							showIcon
							title={texts.previousReplaced}
						/>
					)}
					{error && <Alert type="error" showIcon title={error} />}
				</Modal>
			)}
			{refreshing && (
				<OperationProgressModal
					open
					title={operations.refresh}
					progress={progress.progress}
					cancellable
					cancelText={operations.cancel}
					onCancel={() => void cancelOperation().catch(() => false)}
					text={progress.progress
						? describeProgress(progress.progress, operations)
						: undefined}
				/>
			)}
		</ArchiveGuardContext.Provider>
	)
}
