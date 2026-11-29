import type { BackupDto } from '@/api/archive'
import { isConflict } from '@/api/archive'
import { errorMessage } from '@/api/errors'
import { describeProgress, operationTitle } from '@/api/operations'
import { OperationProgressModal, useOperationProgress } from '@/components/operation-progress'
import { useConfig } from '@/config'
import { LOCALES } from '@/utilities/localization'
import { formatString } from '@/utilities/strings'
import { App as AntApp, Button, Empty, Listy, Modal, Space, Spin, Tag } from 'antd'
import { useCallback, useEffect, useState } from 'react'
import type { BackupsClient } from './client'
import { backupsClient } from './client'
import './backups.scss'

/** Параметры окна копий архива. */
export interface BackupsModalProps {
	/** Окно открыто. */
	open: boolean

	/** Путь к `initial.pak`: без него восстанавливать некуда. */
	archivePath: string | null

	/** Закрывает окно без перезагрузки. */
	onClose(): void

	/** Клиент команд: подменяется в тестах. */
	client?: BackupsClient
}

/**
 * Окно датированных копий архива.
 *
 * Список собирается ядром: имя, дата и размер. Восстановление заменяет архив
 * выбранной копией, само перечитывает его и перезагружает окно — ручное
 * «Перечитать архив» не требуется. Прогресс показывает общий компонент
 * операции; отмена не предусмотрена, поэтому кнопки отмены нет.
 */
export function BackupsModal({
	open,
	archivePath,
	onClose,
	client = backupsClient
}: BackupsModalProps) {
	const { message, modal } = AntApp.useApp()
	const config = useConfig()
	const texts = LOCALES[config.lang].backups
	const operations = LOCALES[config.lang].operations
	const errors = LOCALES[config.lang].errors
	const progress = useOperationProgress(['restore'])
	const [copies, setCopies] = useState<BackupDto[] | null>(null)
	const [selected, setSelected] = useState<string | null>(null)
	const [restoring, setRestoring] = useState(false)

	const load = useCallback(() => {
		void client.list().then(
			next => {
				setCopies(next)
				setSelected(null)
				setRestoring(false)
			},
			reason => {
				setCopies([])
				message.error(errorMessage(reason))
			}
		)
	}, [client, message])

	useEffect(() => {
		if (open) {
			load()
		}
	}, [load, open])

	/** Восстанавливает выбранную копию: окно перезагрузится после успеха. */
	async function restore() {
		if (!archivePath || !selected) {
			return
		}

		progress.reset()
		setRestoring(true)

		try {
			const result = await client.restore(archivePath, selected)

			message.success(formatString(texts.done, String(result.files)))
			onClose()
			client.reload()
		} catch (reason) {
			setRestoring(false)
			message.error(isConflict(reason) ? errors.dirty : errorMessage(reason))
		}
	}

	function confirm() {
		if (!selected) {
			return
		}

		modal.confirm({
			title: texts.confirm,
			content: texts.confirmText,
			okText: texts.restore,
			cancelText: operations.cancel,
			okButtonProps: { danger: true },
			onOk: () => void restore()
		})
	}

	return (
		<>
			<Modal
				open={open && !restoring}
				title={texts.title}
				width={560}
				centered
				onCancel={onClose}
				footer={(
					<Space>
						<Button onClick={load}>{texts.refresh}</Button>
						<Button onClick={onClose}>{operations.cancel}</Button>
						<Button type="primary" danger disabled={!selected} onClick={confirm}>
							{texts.restore}
						</Button>
					</Space>
				)}
			>
				{copies === null
					? <div className="backups-loading"><Spin /></div>
					: copies.length === 0
						? <Empty description={texts.empty} />
						: (
							<Listy
								className="backups-list"
								items={copies}
								rowKey="name"
								itemRender={copy => (
									<button
										type="button"
										className={copy.name === selected ? 'backups-item backups-item-selected' : 'backups-item'}
										onClick={() => setSelected(copy.name)}
									>
										<span className="backups-name">{copy.name}</span>
										{copy.dated
											? <Tag>{texts.dated}</Tag>
											: <Tag color="gold">{texts.original}</Tag>}
										<span className="backups-meta">
											{`${texts.date}: ${formatDate(copy.modifiedMs)}`}
										</span>
										<span className="backups-meta">
											{`${texts.size}: ${formatSize(copy.size)}`}
										</span>
									</button>
								)}
							/>
						)}
			</Modal>
			{restoring && (
				<OperationProgressModal
					open
					title={operationTitle('restore', operations)}
					progress={progress.progress}
					cancellable={false}
					cancelText={operations.cancel}
					onCancel={() => {}}
					text={progress.progress
						? describeProgress(progress.progress, operations)
						: operations.archive}
				/>
			)}
		</>
	)
}

/** Дата копии в локальном формате. */
function formatDate(value: number | null): string {
	return new Date(value ?? 0).toLocaleString()
}

/** Размер копии в удобных единицах. */
function formatSize(value: number | null): string {
	const bytes = value ?? 0

	if (bytes < 1024) {
		return `${bytes} B`
	}

	const units = ['KB', 'MB', 'GB']
	let size = bytes / 1024
	let unit = 0

	while (size >= 1024 && unit < units.length - 1) {
		size /= 1024
		unit += 1
	}

	return `${size.toFixed(1)} ${units[unit]}`
}
