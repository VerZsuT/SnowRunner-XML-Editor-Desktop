import type { OperationKind, OperationProgress } from '@/api/operations'
import { Button, Modal, Progress, Typography } from 'antd'
import { useEffect, useRef, useState } from 'react'
import type { OperationClient } from './client'
import { operationClient } from './client'
import './operation-progress.scss'

/** Параметры окна прогресса операции. */
export interface OperationProgressModalProps {
	/** Окно открыто. */
	open: boolean

	/** Название операции. */
	title: string

	/** Последний прогресс; `null` — команда ещё не прислала событие. */
	progress: OperationProgress | null

	/** Операцию можно прервать. */
	cancellable: boolean

	/** Подпись кнопки отмены. */
	cancelText: string

	/** Запрос отмены. */
	onCancel(): void

	/** Текст под шкалой; по умолчанию — имя обрабатываемого файла. */
	text?: string
}

/**
 * Окно прогресса длительной операции.
 *
 * Проценты показываются, только когда объём известен; при неизвестном объёме
 * остаётся надпись «Сборка архива…». Кнопка отмены скрыта, если операция
 * не прерывается или ещё не прислала счётчик.
 */
export function OperationProgressModal({
	open,
	title,
	progress,
	cancellable,
	cancelText,
	onCancel,
	text
}: OperationProgressModalProps) {
	const known = progress !== null && progress.total > 0
	const percent = known ? Math.round((progress.current / progress.total) * 100) : 0
	const message = text ?? progress?.file ?? ''

	return (
		<Modal
			open={open}
			title={title}
			width={440}
			centered
			closable={false}
			keyboard={false}
			destroyOnHidden
			mask={{ closable: false }}
			footer={cancellable && known
				? <Button danger onClick={onCancel}>{cancelText}</Button>
				: null}
		>
			<div className="operation-progress">
				<Progress percent={percent} status="active" showInfo={known} />
				{message && (
					<Typography.Text className="operation-progress-file" ellipsis={{ tooltip: message }}>
						{message}
					</Typography.Text>
				)}
			</div>
		</Modal>
	)
}

/** Прогресс операции и сброс перед новым запуском. */
export interface UseOperationProgressResult {
	/** Последний прогресс операций выбранных видов. */
	progress: OperationProgress | null

	/** Забыть прогресс прошлой операции. */
	reset(): void
}

/** Подписка на прогресс операций указанных видов. */
export function useOperationProgress(
	kinds: OperationKind[],
	client: OperationClient = operationClient
): UseOperationProgressResult {
	const [progress, setProgress] = useState<OperationProgress | null>(null)
	const filter = useRef(kinds)
	const key = kinds.join(',')

	useEffect(() => {
		filter.current = kinds
	})

	useEffect(() => {
		let cancelled = false
		let stop: (() => void) | undefined

		void client.subscribe(next => {
			if (!cancelled && filter.current.includes(next.operation)) {
				setProgress(next)
			}
		})
			.then(unlisten => {
				if (cancelled) {
					unlisten()
				} else {
					stop = unlisten
				}
			})
			.catch(() => {
				// Без события прогресса операция всё равно выполняется.
			})

		return () => {
			cancelled = true
			stop?.()
		}
	}, [client, key])

	return { progress, reset: () => setProgress(null) }
}
