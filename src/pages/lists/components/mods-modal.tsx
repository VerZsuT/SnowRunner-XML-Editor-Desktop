import type { ModCandidate, ModEntry } from '@/api/bindings'
import { isConflict } from '@/api/archive'
import { addMod, findMods, listMods, removeMod, syncMods } from '@/api/mods'
import type { SyncModsResultDto } from '@/api/mods'
import { cancelOperation, describeProgress } from '@/api/operations'
import { useOperationProgress } from '@/components/operation-progress'
import { useConfig } from '@/config'
import type { Locale } from '@/utilities/localization'
import { LOCALES } from '@/utilities/localization'
import { waitMinimum } from '@/utilities/timing'
import { DeleteOutlined, PlusOutlined, SyncOutlined } from '@ant-design/icons'
import { open as openDialog } from '@tauri-apps/plugin-dialog'
import { App as AntApp, Button, Checkbox, Empty, Input, Modal, Progress, Spin, Typography } from 'antd'
import { useEffect, useState } from 'react'
import './mods-modal.scss'

/** Минимальное время показа прогресса: короткая синхронизация не должна мигать. */
const SYNC_MODAL_MIN_MS = 300

/** Клиент управления модами: подменяется в тестах. */
export interface ModsClient {
	/** Установленные моды. */
	list(): Promise<ModEntry[]>

	/** Моды, найденные по стандартному пути SnowRunner. */
	find(): Promise<ModCandidate[]>

	/** Добавляет `.pak`; возвращает новый список. */
	add(path: string): Promise<ModEntry[]>

	/** Убирает мод; возвращает новый список. */
	remove(name: string): Promise<ModEntry[]>

	/** Пересобирает распакованные моды; `cancelled` — прервано пользователем. */
	sync(): Promise<SyncModsResultDto>
}

/** Клиент управления модами по умолчанию. */
export const modsClient: ModsClient = {
	list: listMods,
	find: findMods,
	add: addMod,
	remove: removeMod,
	sync: syncMods
}

/** Параметры окна модов. */
export interface ModsModalProps {
	/** Окно открыто. */
	open: boolean

	/** Тексты модов из словаря игровых данных. */
	texts: Locale['setup']

	/** Подпись кнопки закрытия. */
	closeText: string

	/** Закрыть окно. */
	onClose(): void

	/** Список модов изменился: страница списков обновляет файлы. */
	onChanged(): void

	/** Клиент команд: подменяется в тестах. */
	client?: ModsClient
}

/**
 * Окно управления модами из списка автомобилей.
 *
 * Повторяет кнопку «Изменить» из 1.4.0: добавление `.pak`, удаление и
 * синхронизация без перехода на отдельный экран.
 */
export function ModsModal({
	open,
	texts,
	closeText,
	onClose,
	onChanged,
	client = modsClient
}: ModsModalProps) {
	const { message } = AntApp.useApp()
	const config = useConfig()
	const operations = LOCALES[config.lang].operations
	const syncProgress = useOperationProgress(['syncMods'])
	const [items, setItems] = useState<ModEntry[] | null>(null)
	const [found, setFound] = useState<ModCandidate[] | null>(null)
	const [selected, setSelected] = useState<string[]>([])
	const [filter, setFilter] = useState('')
	const [busy, setBusy] = useState(false)
	const [syncing, setSyncing] = useState(false)

	useEffect(() => {
		if (!open) {
			return
		}

		let cancelled = false

		client.list().then(
			value => {
				if (!cancelled) {
					setItems(value)
				}
			},
			reason => {
				if (!cancelled) {
					setItems([])
					message.error(toMessage(reason))
				}
			}
		)
		client.find().then(
			value => {
				if (!cancelled) {
					setFound(value)
				}
			},
			reason => {
				if (!cancelled) {
					setFound([])
					message.error(toMessage(reason))
				}
			}
		)

		return () => {
			cancelled = true
		}
	}, [client, message, open])

	function close() {
		setItems(null)
		setFound(null)
		setSelected([])
		setFilter('')
		onClose()
	}

	/** Перечитывает список после частичной ошибки: часть модов уже добавлена. */
	async function reloadList(): Promise<void> {
		try {
			setItems(await client.list())
		} catch {
			// Прежний список остаётся: ошибку чтения уже показал вызывающий.
		}

		onChanged()
	}

	async function addFiles() {
		const selected = await openDialog({
			multiple: true,
			directory: false,
			filters: [{ name: 'mods', extensions: ['pak'] }]
		})
		const files = typeof selected === 'string' ? [selected] : selected

		if (!files?.length) {
			return
		}

		setBusy(true)

		try {
			let next = items ?? []

			for (const path of files) {
				next = await client.add(path)
			}

			setItems(next)
			onChanged()
			message.success(texts.saved)
		} catch (reason) {
			message.error(toMessage(reason))
			// Добавленные до ошибки файлы должны попасть в список.
			await reloadList()
		} finally {
			setBusy(false)
		}
	}

	async function addSelected() {
		if (selected.length === 0) {
			return
		}

		setBusy(true)

		try {
			let next = items ?? []

			for (const path of selected) {
				next = await client.add(path)
			}

			setItems(next)
			setSelected([])
			onChanged()
			message.success(texts.saved)
		} catch (reason) {
			message.error(toMessage(reason))
			await reloadList()
		} finally {
			setBusy(false)
		}
	}

	async function removeItem(name: string) {
		setBusy(true)

		try {
			setItems(await client.remove(name))
			onChanged()
		} catch (reason) {
			message.error(toMessage(reason))
		} finally {
			setBusy(false)
		}
	}

	async function syncItems() {
		const started = Date.now()

		setBusy(true)
		setSyncing(true)
		syncProgress.reset()

		try {
			const result = await client.sync()

			setItems(result.mods)
			onChanged()

			if (result.cancelled) {
				message.info(operations.cancelled)
			} else {
				message.success(texts.saved)
			}
		} catch (reason) {
			message.error(isConflict(reason) ? operations.busy : toMessage(reason))
		} finally {
			// Прогресс живёт не меньше 300 мс, затем окно возвращается в исходный вид.
			await waitMinimum(started, SYNC_MODAL_MIN_MS)
			syncProgress.reset()
			setSyncing(false)
			setBusy(false)
		}
	}

	const installedPaths = new Set((items ?? []).map(mod => mod.path.toLowerCase()))
	const available = (found ?? []).filter(candidate => !installedPaths.has(candidate.path.toLowerCase()))
	// Фильтр по имени не трогает выбор: скрытый мод остаётся отмеченным.
	const query = filter.trim().toLowerCase()
	const visible = query
		? available.filter(candidate => `${candidate.title ?? ''} ${candidate.name}`
			.toLowerCase()
			.includes(query))
		: available
	const visiblePaths = visible.map(candidate => candidate.path)
	const visibleSelected = visiblePaths.filter(path => selected.includes(path)).length
	const allVisible = visible.length > 0 && visibleSelected === visible.length
	const someVisible = visibleSelected > 0 && !allVisible

	/** Отмечает или снимает все видимые моды; скрытые фильтром не трогает. */
	function toggleVisible(checked: boolean) {
		setSelected(current => checked
			? [...current, ...visiblePaths.filter(path => !current.includes(path))]
			: current.filter(path => !visiblePaths.includes(path)))
	}

	return (
		<Modal
			open={open}
			title={texts.mods}
			width={520}
			onCancel={close}
			footer={<Button type="primary" onClick={close}>{closeText}</Button>}
		>
			{items === null
				? <div className="mods-modal-spin"><Spin /></div>
				: (
					<>
						{items.length === 0
							? <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description={texts.noMods} />
							: (
								<div className="mods-modal-list">
									{items.map(mod => (
										<div key={mod.name} className="mods-modal-item">
											<div className="mods-modal-info">
												<Typography.Text ellipsis={{ tooltip: mod.path }}>
													{modLabel(mod)}
												</Typography.Text>
												<Typography.Text type="secondary" ellipsis={{ tooltip: mod.path }}>
													{mod.path}
												</Typography.Text>
											</div>
											<Button
												type="text"
												danger
												disabled={busy}
												icon={<DeleteOutlined />}
												title={texts.removeMod}
												onClick={() => void removeItem(mod.name)}
											/>
										</div>
									))}
								</div>
							)}
						<div className="mods-modal-found">
							<div className="mods-modal-found-head">
								<Typography.Text strong>{texts.foundMods}</Typography.Text>
								{available.length > 0 && (
									<Checkbox
										className="mods-modal-select-all"
										checked={allVisible}
										indeterminate={someVisible}
										disabled={busy || visible.length === 0}
										onChange={event => toggleVisible(event.target.checked)}
									>
										{texts.selectAll}
									</Checkbox>
								)}
							</div>
							{found === null
								? <div className="mods-modal-spin"><Spin size="small" /></div>
								: available.length === 0
									? <Typography.Text type="secondary">{texts.noFoundMods}</Typography.Text>
									: (
										<>
											<Input
												allowClear
												size="small"
												placeholder={texts.filterMods}
												value={filter}
												onChange={event => setFilter(event.target.value)}
											/>
											{visible.length === 0
												? <Typography.Text type="secondary">{texts.noModsMatch}</Typography.Text>
												: (
													<div className="mods-modal-list mods-modal-found-list">
														{visible.map(candidate => (
															<Checkbox
																key={candidate.path}
																checked={selected.includes(candidate.path)}
																disabled={busy}
																onChange={event => setSelected(current => event.target.checked
																	? [...current, candidate.path]
																	: current.filter(path => path !== candidate.path))}
															>
																<span className="mods-modal-name" title={candidate.path}>
																	{candidateLabel(candidate)}
																	{candidate.title && (
																		<span className="mods-modal-file">
																			{fileName(candidate.path)}
																		</span>
																	)}
																</span>
															</Checkbox>
														))}
													</div>
												)}
										</>
									)}
							{available.length > 0 && (
								<Button
									type="primary"
									loading={busy}
									disabled={selected.length === 0}
									onClick={() => void addSelected()}
								>
									{texts.addSelected}
								</Button>
							)}
						</div>
						{syncing && (
							<div className="mods-modal-progress">
								<Progress
									percent={syncProgress.progress && syncProgress.progress.total > 0
										? Math.round((syncProgress.progress.current / syncProgress.progress.total) * 100)
										: 0}
									status="active"
									showInfo={!!syncProgress.progress && syncProgress.progress.total > 0}
								/>
								<Typography.Text type="secondary">
									{syncProgress.progress
										? describeProgress(syncProgress.progress, operations)
										: operations.sync}
								</Typography.Text>
								{syncProgress.progress !== null && syncProgress.progress.total > 0 && (
									<Button
										danger
										size="small"
										onClick={() => void cancelOperation().catch(() => false)}
									>
										{operations.cancel}
									</Button>
								)}
							</div>
						)}
						<div className="mods-modal-actions">
							<Button loading={busy} icon={<PlusOutlined />} onClick={() => void addFiles()}>
								{texts.addMod}
							</Button>
							<Button disabled={busy} icon={<SyncOutlined />} onClick={() => void syncItems()}>
								{texts.syncMods}
							</Button>
						</div>
					</>
				)}
		</Modal>
	)
}

/** Текст ошибки. */
function toMessage(reason: unknown): string {
	return reason instanceof Error ? reason.message : String(reason)
}

/** Последний компонент пути: имя файла. */
function fileName(path: string): string {
	const index = Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\'))

	return index >= 0 ? path.slice(index + 1) : path
}

/** Каталог, в котором лежит `.pak`; `null` — путь без каталога. */
function folderName(path: string): string | null {
	const index = Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\'))

	if (index <= 0) {
		return null
	}

	const parent = path.slice(0, index)
	const parentIndex = Math.max(parent.lastIndexOf('/'), parent.lastIndexOf('\\'))

	return parent.slice(parentIndex + 1) || null
}

/**
 * Подпись установленного мода.
 *
 * Настоящее название приходит из `modio.json`; у прежних записей его нет,
 * поэтому показываются файл и каталог mod.io — без каталога `pc.pak` не
 * различает моды.
 */
export function modLabel(mod: ModEntry): string {
	if (mod.title) {
		return mod.title
	}

	const folder = folderName(mod.path)

	return folder ? `${mod.fileName} — ${folder}` : mod.fileName
}

/** Подпись найденного мода: название из `modio.json`, иначе файл и каталог. */
function candidateLabel(candidate: ModCandidate): string {
	if (candidate.title) {
		return candidate.title
	}

	const file = fileName(candidate.path)
	const folder = folderName(candidate.path)

	// Каталог полезен только для `pc.pak`: у остальных имя файла говорит само.
	return folder && candidate.name.toLowerCase() === 'pc' ? `${file} — ${folder}` : file
}
