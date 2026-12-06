import { isArchiveChanged, isConflict } from '@/api/archive'
import type {
	EpfImportFailure,
	EpfImportManyReport,
	EpfScope,
	EpfScanReport,
	GameTexts,
	VehicleFile
} from '@/api/bindings'
import type { EpfTransferClient } from '@/api/epf'
import { epfTransferClient } from '@/api/epf'
import type { OperationProgress } from '@/api/operations'
import { cancelOperation, describeProgress, operationTitle } from '@/api/operations'
import type { VehicleCategory } from '@/api/vehicles'
import { EpfScopeFields } from '@/components/epf-scope'
import { OperationProgressModal, useOperationProgress } from '@/components/operation-progress'
import type { Locale } from '@/utilities/localization'
import { formatString } from '@/utilities/strings'
import { open, save } from '@tauri-apps/plugin-dialog'
import { Alert, App as AntApp, Button, Empty, Input, Modal, Segmented, Select, Space, Spin } from 'antd'
import { useCallback, useEffect, useMemo, useState } from 'react'
import type { TransferCategory, TransferFilters, TransferRow } from '../epf-transfer'
import {
	buildExportRows,
	buildImportRows,
	filterTransferRows,
	sortTransferRows
} from '../epf-transfer'
import type { VehicleSource } from '../utilities'
import { TransferList, TransferSelectHeader } from './epf-transfer-list'
import './epf-transfer.scss'

/** Состав данных `.epf` по умолчанию: переносятся все разделы. */
const DEFAULT_SCOPE: EpfScope = { main: true, related: true, addons: true, actions: true }

/** Фильтр системного диалога файлов. */
const EPF_FILTERS = [{ name: 'EPF', extensions: ['epf'] }]

/** Режим модалки: выбор действия, импорт или экспорт. */
type TransferMode = 'choice' | 'import' | 'export'

/** Параметры модалки массового импорта и экспорта `.epf`. */
export interface EpfTransferModalProps {
	/** Окно открыто. */
	open: boolean

	/** Категория основного списка: модалка открывается на ней. */
	category: VehicleCategory

	/** Загрузчик файлов категории из архива. */
	load(category: VehicleCategory): Promise<VehicleFile[]>

	/** Игровые переводы названий. */
	gameTexts: GameTexts | null

	/** Тексты списка: источники, классы, поиск. */
	texts: Locale['lists']

	/** Тексты `.epf`. */
	epf: Locale['epf']

	/** Тексты операций. */
	operations: Locale['operations']

	/** Клиент команд `.epf`: подменяется в тестах. */
	client?: EpfTransferClient

	/** Закрыть модалку. */
	onClose(): void

	/** Импорт записан: список нужно перечитать. */
	onImported(categories: TransferCategory[]): void

	/** Архив изменился: показать предупреждение. */
	onArchiveChanged(): void
}

/**
 * Модалка массового импорта и экспорта `.epf`.
 *
 * Сначала пользователь выбирает действие. Импорт открывает системный диалог
 * нескольких файлов, читает их и показывает найденные автомобили; экспорт
 * показывает файлы текущей категории. У модалки свои категория, фильтры,
 * поиск и выбор — состояние основного списка не читается и не меняется.
 */
export function EpfTransferModal({
	open: isOpen,
	category,
	load,
	gameTexts,
	texts,
	epf,
	operations,
	client = epfTransferClient,
	onClose,
	onImported,
	onArchiveChanged
}: EpfTransferModalProps) {
	const { message } = AntApp.useApp()
	const progress = useOperationProgress(['importEpf', 'exportEpf'])
	const [mode, setMode] = useState<TransferMode>('choice')
	const [listCategory, setListCategory] = useState<TransferCategory>(category)
	const [scan, setScan] = useState<EpfScanReport | null>(null)
	const [scanning, setScanning] = useState(false)
	const [files, setFiles] = useState<Partial<Record<TransferCategory, VehicleFile[]>>>({})
	const [loadingCategory, setLoadingCategory] = useState<TransferCategory | null>(null)
	const [source, setSource] = useState<VehicleSource>('all')
	const [truckType, setTruckType] = useState('')
	const [search, setSearch] = useState('')
	const [selected, setSelected] = useState<Set<string>>(() => new Set())
	const [sourceIndexes, setSourceIndexes] = useState<Record<string, number>>({})
	const [scope, setScope] = useState<EpfScope>({ ...DEFAULT_SCOPE })
	const [busy, setBusy] = useState(false)
	const [failures, setFailures] = useState<EpfImportFailure[]>([])
	const [error, setError] = useState<string | null>(null)

	/** Приводит модалку в исходное состояние. */
	function reset(): void {
		setMode('choice')
		setListCategory(category)
		setScan(null)
		setScanning(false)
		setFiles({})
		setLoadingCategory(null)
		setSource('all')
		setTruckType('')
		setSearch('')
		setSelected(new Set())
		setSourceIndexes({})
		setScope({ ...DEFAULT_SCOPE })
		setBusy(false)
		setFailures([])
		setError(null)
	}

	// Каждое открытие начинается с выбора действия и включённых разделов.
	useEffect(() => {
		if (!isOpen) {
			return
		}

		// Состояние прошлого сеанса не должно просачиваться в новое открытие.
		// oxlint-disable-next-line react/set-state-in-effect
		reset()
		// `category` — начальная категория: при открытии берётся текущая в списке.
		// oxlint-disable-next-line react-hooks/exhaustive-deps
	}, [isOpen, category])

	// Файлы архива нужны для сопоставления записей и списка экспорта.
	// Сначала загружается только текущая вкладка: вторая категория — при
	// переключении Segmented. Загрузчик модалки кэширует списки, повторов нет.
	useEffect(() => {
		if (!isOpen || mode === 'choice' || files[listCategory] !== undefined) {
			return
		}

		let cancelled = false

		// oxlint-disable-next-line react/set-state-in-effect
		setLoadingCategory(listCategory)
		void load(listCategory)
			.then(list => {
				if (cancelled) {
					return
				}

				// Список и снятие загрузки — одним обновлением: если снимать
				// флаг в `finally`, эффект успевает очиститься после `files`
				// и флаг остаётся навсегда (бесконечный спиннер).
				setFiles(current => ({ ...current, [listCategory]: list }))
				setLoadingCategory(null)
			})
			.catch(reason => {
				if (!cancelled) {
					setError(toMessage(reason))
					setLoadingCategory(null)
				}
			})

		return () => {
			cancelled = true
		}
		// `files` в зависимостях: после загрузки текущей категории эффект видит
		// готовый набор и останавливается; иначе повторный запуск был бы
		// бесконечным.
		// oxlint-disable-next-line react-hooks/exhaustive-deps
	}, [isOpen, mode, load, listCategory, files])

	const filters = useMemo<TransferFilters>(
		() => ({ source, truckType, search }),
		[search, source, truckType]
	)

	// Строки категорий: загруженная вкладка считается полностью, вторая — по
	// мере загрузки (в импорте её состав уже известен из сканирования).
	const rawRows = useMemo<Record<TransferCategory, TransferRow[]>>(() => {
		if (mode === 'import' && scan) {
			return {
				trucks: buildImportRows(scan, 'trucks', files.trucks ?? []),
				trailers: buildImportRows(scan, 'trailers', files.trailers ?? [])
			}
		}

		if (mode === 'export') {
			return {
				trucks: buildExportRows(files.trucks ?? [], 'trucks'),
				trailers: buildExportRows(files.trailers ?? [], 'trailers')
			}
		}

		return { trucks: [], trailers: [] }
	}, [files, mode, scan])

	const visibleRows = useMemo(
		() => sortTransferRows(filterTransferRows(rawRows[listCategory], filters)),
		[filters, listCategory, rawRows]
	)

	const selectedRows = useMemo(
		() => [...rawRows.trucks, ...rawRows.trailers]
			.filter(row => row.available && selected.has(row.key)),
		[rawRows, selected]
	)

	const availableVisible = visibleRows.filter(row => row.available)
	const selectedVisible = availableVisible.filter(row => selected.has(row.key))
	const allSelected = availableVisible.length > 0 && selectedVisible.length === availableVisible.length
	const indeterminate = selectedVisible.length > 0 && !allSelected
	const hasScope = scope.main || scope.related || scope.addons || scope.actions
	const canConfirm = selectedRows.length > 0 && hasScope && !busy
	const loading = loadingCategory === listCategory || scanning

	/** Возвращает строку в список выбора действия. */
	function back(): void {
		setMode('choice')
		setScan(null)
		setSelected(new Set())
		setSourceIndexes({})
		setFailures([])
		setError(null)
	}

	/** Открывает системный диалог файлов и читает выбранные `.epf`. */
	async function chooseFiles(): Promise<void> {
		const paths = await open({ multiple: true, directory: false, filters: EPF_FILTERS })

		// Отмена диалога оставляет модалку на выборе действия или на списке.
		if (!paths || paths.length === 0) {
			return
		}

		setMode('import')
		setScanning(true)
		setError(null)
		setFailures([])

		try {
			const report = await client.scan(paths)

			setScan(report)
		} catch (reason) {
			setError(toMessage(reason))
		}

		setScanning(false)
	}

	/**
	 * Переключает выбор строки.
	 *
	 * Колбэк стабилен: строки списка мемоизированы, иначе выбор одной строки
	 * перерисовывал бы все.
	 */
	const toggle = useCallback((key: string): void => {
		setSelected(current => {
			const next = new Set(current)

			if (next.has(key)) {
				next.delete(key)
			} else {
				next.add(key)
			}

			return next
		})
	}, [])

	/** Меняет источник значений строки; стабилен по той же причине, что {@link toggle}. */
	const changeSource = useCallback((key: string, index: number): void => {
		setSourceIndexes(current => ({ ...current, [key]: index }))
	}, [])

	/** Выбирает все видимые доступные строки или снимает выбор. */
	function toggleAll(): void {
		setSelected(current => {
			const next = new Set(current)

			for (const row of availableVisible) {
				if (allSelected) {
					next.delete(row.key)
				} else {
					next.add(row.key)
				}
			}

			return next
		})
	}

	/** Закрывает модалку и сбрасывает состояние. */
	function close(): void {
		reset()
		onClose()
	}

	/** Пункты записей для команды импорта: целевой файл и источник значений. */
	function importItems(): Array<{ path: string, name: string, kind: 'truck' | 'trailer', modName: string | null }> {
		const items: Array<{ path: string, name: string, kind: 'truck' | 'trailer', modName: string | null }> = []

		for (const row of selectedRows) {
			const index = sourceIndexes[row.key] ?? row.sourceIndex
			const item = row.sources[index] ?? row.sources[0]

			if (!item) {
				continue
			}

			items.push({
				path: item.path,
				name: row.file.name,
				kind: row.category === 'trailers' ? 'trailer' as const : 'truck' as const,
				modName: row.file.modName
			})
		}

		return items
	}

	/** Пункты записей для команды экспорта. */
	function exportItems(): Array<{ name: string, kind: 'truck' | 'trailer', modName: string | null }> {
		return selectedRows.map(row => ({
			name: row.file.name,
			kind: row.category === 'trailers' ? 'trailer' as const : 'truck' as const,
			modName: row.file.modName
		}))
	}

	/** Показывает итог импорта и решает, закрывать ли модалку. */
	function finishImport(report: EpfImportManyReport, categories: TransferCategory[]): void {
		setBusy(false)

		if (report.cancelled) {
			message.info(operations.cancelled)

			return
		}

		if (report.errors.length > 0) {
			setFailures(report.errors)

			if (report.imported > 0) {
				showImportMessages(report)
				onImported(categories)
			}

			return
		}

		if (report.imported === 0) {
			message.info(epf.unchanged)
			close()

			return
		}

		showImportMessages(report)
		onImported(categories)
		close()
	}

	/** Сообщения об успешном импорте: счётчики, бэкап и конфликты. */
	function showImportMessages(report: EpfImportManyReport): void {
		message.success(formatString(
			epf.imported,
			String(report.imported),
			String(report.attributes),
			String(report.related),
			String(report.addons),
			String(report.actions)
		))

		if (report.backup) {
			message.info(formatString(epf.backup, report.backup))
		}

		if (report.overridden > 0) {
			message.warning(formatString(epf.overridden, String(report.overridden)))
		}

		if (report.shared > 0) {
			message.info(formatString(epf.shared, String(report.shared)))
		}

		if (report.missingRelated > 0) {
			message.warning(formatString(epf.missingRelated, String(report.missingRelated)))
		}

		if (report.missingAddons > 0) {
			message.warning(formatString(epf.missingAddons, String(report.missingAddons)))
		}
	}

	/** Импортирует выбранные автомобили: команда сама пишет граф и архив. */
	async function runImport(): Promise<void> {
		if (!canConfirm) {
			return
		}

		const items = importItems()

		if (items.length === 0) {
			return
		}

		const categories = [...new Set(selectedRows.map(row => row.category))]

		setBusy(true)
		setFailures([])
		setError(null)
		progress.reset()

		try {
			const report = await client.importMany(items, scope)

			finishImport(report, categories)
		} catch (reason) {
			setBusy(false)

			if (isArchiveChanged(reason)) {
				close()
				onArchiveChanged()

				return
			}

			if (isConflict(reason)) {
				message.warning(operations.busy)

				return
			}

			setError(toMessage(reason))
		}
	}

	/** Экспортирует выбранные автомобили в один файл. */
	async function runExport(): Promise<void> {
		if (!canConfirm) {
			return
		}

		const items = exportItems()

		if (items.length === 0) {
			return
		}

		const path = await save({
			defaultPath: `${epf.exportDefault}.epf`,
			filters: EPF_FILTERS
		})

		if (!path) {
			return
		}

		setBusy(true)
		setFailures([])
		setError(null)
		progress.reset()

		try {
			const report = await client.exportMany(items, path, scope)

			setBusy(false)

			if (report.cancelled) {
				message.info(operations.cancelled)

				return
			}

			if (report.errors.length > 0) {
				setFailures(report.errors)

				if (report.exported > 0) {
					message.success(exportMessage(report))
				}

				return
			}

			message.success(exportMessage(report))
			close()
		} catch (reason) {
			setBusy(false)

			if (isConflict(reason)) {
				message.warning(operations.busy)

				return
			}

			setError(toMessage(reason))
		}
	}

	/** Сообщение об успешном экспорте. */
	function exportMessage(report: { exported: number, attributes: number, related: number, addons: number }): string {
		return formatString(
			epf.exported,
			String(report.exported),
			String(report.attributes),
			String(report.related),
			String(report.addons)
		)
	}

	// Вторая категория грузится при переключении вкладки: до загрузки её число
	// в списке экспорта неизвестно, в импорте — уже посчитано по сканированию.
	function categoryTitle(item: TransferCategory): string {
		const title = item === 'trucks' ? texts.trucksCategory : texts.trailersCategory

		if (mode === 'export' && files[item] === undefined) {
			return title
		}

		return `${title} (${rawRows[item].length})`
	}

	const categories = [
		{ label: categoryTitle('trucks'), value: 'trucks' },
		{ label: categoryTitle('trailers'), value: 'trailers' }
	]

	const sources = [
		{ label: texts.allSources, value: 'all' },
		{ label: texts.mainSource, value: 'main' },
		{ label: texts.dlcSource, value: 'dlc' },
		{ label: texts.modsSource, value: 'mods' }
	]

	const types = [
		{ label: texts.allTypes, value: '' },
		{ label: texts.heavyType, value: 'HEAVY' },
		{ label: texts.heavyDutyType, value: 'HEAVY_DUTY' },
		{ label: texts.highwayType, value: 'HIGHWAY' },
		{ label: texts.offroadType, value: 'OFFROAD' },
		{ label: texts.scoutType, value: 'SCOUT' },
		{ label: texts.specialType, value: 'SPECIAL' }
	]

	const failedFiles = (scan?.files ?? []).filter(file => file.error)
	const legacyFiles = (scan?.files ?? []).filter(file => !file.error && file.version === '3.0')
	const emptyScan = scan !== null && scan.files.length > 0
		&& scan.files.every(file => !file.error && file.entries.length === 0)

	/** Подпись класса трака; стабильна, чтобы строки списка не перерисовывались. */
	const typeLabel = useCallback((value: string | null): string | null => {
		switch (value) {
			case 'HEAVY': return texts.heavyType
			case 'HEAVY_DUTY': return texts.heavyDutyType
			case 'HIGHWAY': return texts.highwayType
			case 'OFFROAD': return texts.offroadType
			case 'SCOUT': return texts.scoutType
			case 'SPECIAL': return texts.specialType
			default: return null
		}
	}, [texts])

	const title = mode === 'choice'
		? epf.title
		: mode === 'import'
			? epf.importTitle
			: epf.exportTitle

	return (
		<>
			<Modal
				open={isOpen}
				title={title}
				width={800}
				centered
				className="epf-transfer-modal"
				styles={{
					// Корень — колонка с ограничением по высоте: шапка и футер
					// всегда видны, прокручивается только тело модалки.
					container: {
						display: 'flex',
						flexDirection: 'column',
						maxHeight: '80vh'
					},
					header: { flex: 'none' },
					body: {
						flex: '1 1 auto',
						minHeight: 0,
						overflowY: 'auto',
						scrollbarGutter: 'stable',
						// У контейнера модалки отступ 24px, и трек полосы
						// прокрутки отрывается от края окна. Отрицательный
						// отступ выводит её на 10px правее, `paddingRight`
						// сохраняет прежнюю ширину содержимого.
						marginRight: -10,
						paddingRight: 10
					},
					footer: { flex: 'none' }
				}}
				closable={!busy}
				keyboard={!busy}
				destroyOnHidden
				mask={{ closable: false }}
				onCancel={() => {
					if (!busy) {
						close()
					}
				}}
				footer={(
					<Space>
						{mode !== 'choice' && (
							<Button disabled={busy} onClick={back}>
								{epf.back}
							</Button>
						)}
						<Button disabled={busy} onClick={close}>
							{mode === 'choice' ? epf.close : epf.cancel}
						</Button>
						{mode === 'import' && (
							<Button type="primary" loading={busy} disabled={!canConfirm} onClick={() => void runImport()}>
								{epf.importAction}
							</Button>
						)}
						{mode === 'export' && (
							<Button type="primary" loading={busy} disabled={!canConfirm} onClick={() => void runExport()}>
								{epf.exportAction}
							</Button>
						)}
					</Space>
				)}
			>
				{mode === 'choice'
					? (
						<div className="epf-transfer-choice">
							<Button className="epf-transfer-action" onClick={() => void chooseFiles()}>
								<span className="epf-transfer-action-title">{epf.import}</span>
								<span className="epf-transfer-action-hint">{epf.importHint}</span>
							</Button>
							<Button className="epf-transfer-action" onClick={() => setMode('export')}>
								<span className="epf-transfer-action-title">{epf.export}</span>
								<span className="epf-transfer-action-hint">{epf.exportHint}</span>
							</Button>
						</div>
					)
					: (
						<div className="epf-transfer-content">
							<div className="epf-transfer-toolbar">
								<Segmented
									options={categories}
									value={listCategory}
									onChange={value => {
										setListCategory(value as TransferCategory)
										setTruckType('')
									}}
								/>
								{mode === 'import' && (
									<Button disabled={busy || scanning} onClick={() => void chooseFiles()}>
										{epf.chooseFiles}
									</Button>
								)}
							</div>
							{failedFiles.length > 0 && (
								<Alert
									type="warning"
									showIcon
									title={epf.fileErrors}
									description={(
										<ul className="epf-transfer-list">
											{failedFiles.map(file => (
												<li key={file.path}>
													{file.name}: {file.error}
												</li>
											))}
										</ul>
									)}
								/>
							)}
							{legacyFiles.length > 0 && (
								<Alert
									type="info"
									showIcon
									title={(
										<ul className="epf-transfer-list">
											{legacyFiles.map(file => (
												<li key={file.path}>
													{formatString(epf.legacy, file.name)}
												</li>
											))}
										</ul>
									)}
								/>
							)}
							{emptyScan && (
								<Alert type="info" showIcon title={epf.noEntries} />
							)}
							<div className="epf-transfer-filters">
								<Select
									className="epf-transfer-filter"
									options={sources}
									value={source}
									onChange={value => setSource(value as VehicleSource)}
								/>
								<Select
									className="epf-transfer-filter"
									disabled={listCategory === 'trailers'}
									options={types}
									value={truckType}
									onChange={setTruckType}
								/>
								<Input
									className="epf-transfer-search"
									allowClear
									placeholder={texts.search}
									value={search}
									onChange={event => setSearch(event.target.value)}
								/>
							</div>
							<div className="epf-transfer-scope">
								<EpfScopeFields
									value={scope}
									onChange={setScope}
									texts={epf}
									disabled={busy}
								/>
							</div>
							{!hasScope && (
								<span className="epf-transfer-hint">
									{epf.needChoice}
								</span>
							)}
							<TransferSelectHeader
								allSelected={allSelected}
								indeterminate={indeterminate}
								selected={selectedRows.length}
								disabled={availableVisible.length === 0 || busy}
								epf={epf}
								onToggleAll={toggleAll}
							/>
							<div className="epf-transfer-scroll">
								{loading
									? (
										<div className="epf-transfer-loading">
											<Spin />
										</div>
									)
									: visibleRows.length === 0
										? (
											<Empty
												className="epf-transfer-empty"
												description={mode === 'import' ? epf.noEntries : texts.nothingFound}
											/>
										)
										: (
											<TransferList
												rows={visibleRows}
												mode={mode}
												category={listCategory}
												selected={selected}
												sources={sourceIndexes}
												search={search}
												gameTexts={gameTexts}
												texts={texts}
												epf={epf}
												typeLabel={typeLabel}
												onToggle={toggle}
												onSourceChange={changeSource}
											/>
										)}
							</div>
							{failures.length > 0 && (
								<Alert
									type="error"
									showIcon
									title={epf.failures}
									description={(
										<ul className="epf-transfer-list">
											{failures.map(failure => (
												<li key={`${failure.name}:${failure.message}`}>
													{failure.name}: {failure.message}
												</li>
											))}
										</ul>
									)}
								/>
							)}
							{error && <Alert type="error" showIcon title={error} />}
						</div>
					)}
			</Modal>
			{busy && (
				<OperationProgressModal
					open
					title={operationTitle(mode === 'import' ? 'importEpf' : 'exportEpf', operations)}
					progress={progress.progress}
					cancellable
					cancelText={operations.cancel}
					onCancel={() => void cancelOperation().catch(() => false)}
					text={progressText(mode, progress.progress, epf, operations)}
				/>
			)}
		</>
	)
}

/** Текст под шкалой прогресса. */
function progressText(
	mode: TransferMode,
	text: OperationProgress | null,
	epf: Locale['epf'],
	operations: Locale['operations']
): string {
	if (text && text.total > 0) {
		return describeProgress(text, operations)
	}

	return mode === 'import' ? epf.saving : operations.archive
}

/** Сообщение об ошибке. */
function toMessage(reason: unknown): string {
	return reason instanceof Error ? reason.message : String(reason)
}
