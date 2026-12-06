import { AppstoreOutlined, FilterOutlined, MenuOutlined, SwapOutlined } from '@ant-design/icons'
import { LOCALES } from '@/utilities/localization'
import { isArchiveChanged, isConflict, unpackInitial } from '@/api/archive'
import type { EpfScope, GameTexts, VehicleFile } from '@/api/bindings'
import type { EpfTransferClient } from '@/api/epf'
import { epfTransferClient } from '@/api/epf'
import type { UserLists } from '@/api/lists'
import { loadUserLists, toggleFavorite as toggleFavoriteFile, unmarkEdited } from '@/api/lists'
import { describeProgress } from '@/api/operations'
import { loadConfig, saveConfig } from '@/api/settings'
import { invalidateGameTexts, loadGameTexts } from '@/api/texts'
import { applyConfig, fromConfigDto, useConfig } from '@/config'
import type { VehicleCategory } from '@/api/vehicles'
import { listVehicles } from '@/api/vehicles'
import { useArchiveGuard } from '@/components/archive-guard'
import { EpfScopeDialog } from '@/components/epf-scope'
import { Header } from '@/components/header'
import { OperationProgressModal, useOperationProgress } from '@/components/operation-progress'
import { open } from '@tauri-apps/plugin-dialog'
import { formatString } from '@/utilities/strings'
import { waitMinimum } from '@/utilities/timing'
import { App as AntApp, Button, Empty, Input, Select, Tooltip } from 'antd'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import type { VehicleActions, VehicleTarget } from './actions'
import { vehicleActions } from './actions'
import { cachedVehicles, invalidateVehicles, loadVehiclesCached } from './catalog'
import { EpfTransferModal } from './components/epf-transfer'
import type { ModsClient } from './components/mods-modal'
import { ModsModal } from './components/mods-modal'
import { ListsSkeleton } from './components/skeleton'
import type { ListMode } from './components/vehicle-item'
import { VehicleItem } from './components/vehicle-item'
import { invalidateModPreviews } from './mod-preview'
import type { VehicleSource } from './utilities'
import { filterVehicles, sortVehicles, vehicleName } from './utilities'
import './lists.scss'

/** Минимальное время показа окна импорта: короткая запись не должна мигать. */
const IMPORT_MODAL_MIN_MS = 500

/** Состав данных `.epf` по умолчанию: переносятся все разделы. */
const DEFAULT_EPF_SCOPE: EpfScope = { main: true, related: true, addons: true, actions: true }

/** Одиночное действие обмена из контекстного меню: ждёт подтверждения состава. */
interface EpfTarget {
	/** Файл, над которым выполняется действие. */
	file: VehicleFile

	/** Действие: импорт или экспорт. */
	action: 'import' | 'export'
}

/** Параметры страницы списков. */
export interface ListsPageProps {
	/** Открыть редактор автомобиля; `modName` задаёт мод источника. */
	onOpen(name: string, kind: 'truck' | 'trailer', modName: string | null): void

	/** Загрузчик списка: подменяется в тестах. */
	load?(category: VehicleCategory): Promise<VehicleFile[]>

	/** Загрузчик избранного и изменённых файлов: подменяется в тестах. */
	lists?(): Promise<UserLists>

	/** Переключатель избранного: подменяется в тестах. */
	toggle?(name: string): Promise<boolean>

	/** Снятие метки изменённого файла: подменяется в тестах. */
	unmark?(name: string): Promise<boolean>

	/** Действия контекстного меню: подменяются в тестах. */
	actions?: VehicleActions

	/** Загрузчик игровых переводов: подменяется в тестах. */
	texts?(): Promise<GameTexts>

	/** Экран показан: при возврате из редактора обновляются только пользовательские списки. */
	active?: boolean

	/** Номер изменения файлов: после сохранения в редакторе сбрасывает кэш списка. */
	filesRevision?: number

	/** Клиент управления модами: подменяется в тестах. */
	mods?: ModsClient

	/** Клиент массового обмена `.epf`: подменяется в тестах. */
	transfer?: EpfTransferClient
}

/** Страница списков траков и прицепов. */
export function ListsPage({
	onOpen,
	load = listVehicles,
	lists = loadUserLists,
	toggle = toggleFavoriteFile,
	unmark = unmarkEdited,
	actions = vehicleActions,
	texts: loadTexts = loadGameTexts,
	active = true,
	filesRevision = 0,
	mods,
	transfer = epfTransferClient
}: ListsPageProps) {
	const { message, modal } = AntApp.useApp()
	const { reportChanged } = useArchiveGuard()
	const ui = useConfig()
	// Тексты читаются из состояния: смена языка видна без перезагрузки окна.
	const texts = LOCALES[ui.lang].lists
	const epfTexts = LOCALES[ui.lang].epf
	const modsTexts = LOCALES[ui.lang].setup
	const operations = LOCALES[ui.lang].operations
	const importProgress = useOperationProgress(['saveDocuments'])
	const [importing, setImporting] = useState(false)
	// Время начала записи: до выбора файла в диалоге окно импорта не показывается.
	const importStarted = useRef(0)
	const [category, setCategory] = useState<VehicleCategory>('trucks')
	const [source, setSource] = useState<VehicleSource>('all')
	const [truckType, setTruckType] = useState('')
	const [search, setSearch] = useState('')
	const [mode, setMode] = useState<ListMode>('cards')
	const [filtersOpen, setFiltersOpen] = useState(true)
	const [modsOpen, setModsOpen] = useState(false)
	const [transferOpen, setTransferOpen] = useState(false)
	// Одиночный обмен из правого клика: сначала диалог состава, затем файл.
	const [epfTarget, setEpfTarget] = useState<EpfTarget | null>(null)
	const [epfScope, setEpfScope] = useState<EpfScope>({ ...DEFAULT_EPF_SCOPE })
	const [files, setFiles] = useState<VehicleFile[] | null>(() => {
		const cached = cachedVehicles(load, 'trucks')

		return cached ? sortVehicles(cached) : null
	})
	const [error, setError] = useState<string | null>(null)
	const [reload, setReload] = useState(0)
	const [busy, setBusy] = useState(false)
	const [userLists, setUserLists] = useState<UserLists>({ favorites: [], edited: [] })
	const [gameTexts, setGameTexts] = useState<GameTexts | null>(null)
	// Номер файлов, уже увиденный списком: при сохранении в скрытом редакторе
	// кэш не сбрасывается, а после возврата на экран список перечитывается.
	const seenRevision = useRef(filesRevision)

	useEffect(() => {
		let cancelled = false

		void (async () => {
			try {
				const value = await loadTexts()

				if (!cancelled) {
					setGameTexts(value)
				}
			} catch {
				// Переводы не обязательны: без них остаются ключи и имена файлов.
			}
		})()

		return () => {
			cancelled = true
		}
	}, [loadTexts])

	useEffect(() => {
		if (!active || seenRevision.current === filesRevision) {
			return
		}

		seenRevision.current = filesRevision
		invalidateVehicles(load)
		setReload(value => value + 1)
	}, [active, filesRevision, load])

	useEffect(() => {
		if (!active) {
			return
		}

		let cancelled = false

		void lists().then(
			value => {
				if (!cancelled) {
					setUserLists(value)
				}
			},
			() => {}
		)

		return () => {
			cancelled = true
		}
	}, [active, lists, reload])

	useEffect(() => {
		// Готовый кэш уже показан обработчиком смены категории или начальным состоянием.
		if (cachedVehicles(load, category)) {
			return
		}

		let cancelled = false

		void loadVehiclesCached(load, category).then(
			value => {
				if (!cancelled) {
					setFiles(sortVehicles(value))
				}
			},
			reason => {
				if (!cancelled) {
					setFiles([])
					setError(toMessage(reason))
				}
			}
		)

		return () => {
			cancelled = true
		}
	}, [category, load, reload])

	const favorites = useMemo(() => new Set(userLists.favorites), [userLists.favorites])
	const edited = useMemo(() => new Set(userLists.edited), [userLists.edited])
	const visible = useMemo(
		() => filterVehicles(files ?? [], {
			source,
			truckType,
			search,
			favorites,
			edited,
			label: file => vehicleName(file, gameTexts)
		}),
		[edited, favorites, files, gameTexts, search, source, truckType]
	)
	const hasMods = files?.some(file => file.modName !== null) ?? false
	// Модалке обмена нужны оба списка: вкладки категорий и сопоставление записей.
	// Кэш общий с основным списком, после импорта он сбрасывается.
	const transferLoad = useCallback(
		(target: VehicleCategory) => loadVehiclesCached(load, target),
		[load]
	)

	const categories = [
		{ label: texts.trucksCategory, value: 'trucks' },
		{ label: texts.trailersCategory, value: 'trailers' }
	]

	const sources = [
		{ label: texts.allSources, value: 'all' },
		{ label: texts.mainSource, value: 'main' },
		{ label: texts.dlcSource, value: 'dlc' },
		{ label: texts.modsSource, value: 'mods' },
		{ label: texts.favoritesSource, value: 'favorites' },
		{ label: texts.editedSource, value: 'edited' }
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

	async function unpack() {
		const path = await open({
			multiple: false,
			directory: false,
			filters: [{ name: 'initial.pak', extensions: ['pak'] }]
		})

		if (typeof path !== 'string') {
			return
		}

		setBusy(true)

		try {
			const config = await loadConfig()
			const saved = await saveConfig({ ...config, initialPath: path })

			applyConfig(fromConfigDto(saved))

			const result = await unpackInitial(path)

			if (result.cancelled) {
				message.info(LOCALES[ui.lang].operations.cancelled)

				return
			}

			message.success(formatString(texts.unpacked, String(result.files)))
			invalidateVehicles(load)
			invalidateGameTexts()
			invalidateModPreviews()
			setReload(value => value + 1)
		} catch (reason) {
			message.error(isConflict(reason) ? LOCALES[ui.lang].operations.busy : toMessage(reason))
		}

		setBusy(false)
	}

	async function toggleFavorite(name: string) {
		try {
			const favorite = await toggle(name)

			setUserLists(current => ({
				...current,
				favorites: favorite
					? [...current.favorites.filter(item => item !== name), name]
					: current.favorites.filter(item => item !== name)
			}))
		} catch (reason) {
			message.error(toMessage(reason))
		}
	}

	/** После изменения модов список должен увидеть новые файлы, имена и картинки. */
	function modsChanged() {
		invalidateVehicles(load)
		invalidateGameTexts()
		invalidateModPreviews()

		// Новые строки мода появляются в переводах только после перечитывания:
		// без этого карточка осталась бы с ключом до перезапуска окна.
		void loadTexts().then(
			value => setGameTexts(value),
			() => {
				// Без переводов остаются ключи и имена файлов.
			}
		)

		setReload(value => value + 1)
	}

	function typeLabel(value: string | null): string | null {
		switch (value) {
			case 'HEAVY': return texts.heavyType
			case 'HEAVY_DUTY': return texts.heavyDutyType
			case 'HIGHWAY': return texts.highwayType
			case 'OFFROAD': return texts.offroadType
			case 'SCOUT': return texts.scoutType
			case 'SPECIAL': return texts.specialType
			default: return null
		}
	}

	function target(file: VehicleFile): VehicleTarget {
		return {
			name: file.name,
			kind: category === 'trailers' ? 'trailer' : 'truck',
			modName: file.modName
		}
	}

	/** Открывает диалог состава для одиночного экспорта файла. */
	function requestExport(file: VehicleFile) {
		setEpfScope({ ...DEFAULT_EPF_SCOPE })
		setEpfTarget({ file, action: 'export' })
	}

	/** Открывает диалог состава для одиночного импорта файла. */
	function requestImport(file: VehicleFile) {
		setEpfScope({ ...DEFAULT_EPF_SCOPE })
		setEpfTarget({ file, action: 'import' })
	}

	/** Подтверждение состава: системный диалог файла и операция. */
	function confirmScope() {
		const target = epfTarget

		if (!target) {
			return
		}

		const scope = epfScope

		setEpfTarget(null)

		if (target.action === 'export') {
			void exportFile(target.file, scope)
		} else {
			void importFile(target.file, scope)
		}
	}

	async function exportFile(file: VehicleFile, scope: EpfScope) {
		try {
			const count = await actions.export(target(file), scope)

			if (count !== null) {
				message.success(formatString(texts.exported, String(count)))
			}
		} catch (reason) {
			message.error(toMessage(reason))
		}
	}

	async function importFile(file: VehicleFile, scope: EpfScope) {
		importStarted.current = 0

		try {
			const count = await actions.import(target(file), scope, () => {
				importStarted.current = Date.now()
				importProgress.reset()
				setImporting(true)
			})

			if (count !== null) {
				message.success(formatString(texts.imported, String(count)))
				invalidateVehicles(load, category)
				setReload(value => value + 1)
			}
		} catch (reason) {
			if (isArchiveChanged(reason)) {
				reportChanged()
			} else if (isConflict(reason)) {
				message.warning(operations.busy)
			} else {
				message.error(toMessage(reason))
			}
		} finally {
			const started = importStarted.current

			importStarted.current = 0

			if (started > 0) {
				await waitMinimum(started, IMPORT_MODAL_MIN_MS)
				setImporting(false)
			}
		}
	}

	function resetFile(file: VehicleFile) {
		modal.confirm({
			title: texts.reset,
			content: texts.resetConfirm,
			okText: texts.reset,
			cancelText: texts.cancel,
			okButtonProps: { danger: true },
			onOk: async () => {
				try {
					const report = await actions.reset(target(file))

					// Полный сброс снимает метку: основной файл в выгрузке и
					// действия вернулись к базовому состоянию.
					if (report.canUnmark) {
						await unmark(file.name).catch(() => false)
					}

					if (report.changed > 0) {
						message.success(formatString(texts.resetCount, String(report.changed)))
					} else if (report.hasDefaults) {
						message.info(texts.resetAlready)
					} else if (file.modName !== null) {
						message.warning(texts.resetEmptyMod)
					} else {
						message.warning(texts.resetEmpty)
					}

					if (report.actionsChanged > 0) {
						message.success(formatString(texts.resetActionsCount, String(report.actionsChanged)))
					}

					if (report.actionsSkipped > 0) {
						message.warning(formatString(texts.resetActionsSkipped, String(report.actionsSkipped)))
					}

					invalidateVehicles(load, category)
					setReload(value => value + 1)
				} catch (reason) {
					if (isArchiveChanged(reason)) {
						reportChanged()
					} else {
						message.error(toMessage(reason))
					}
				}
			}
		})
	}

	return (
		<div className="lists">
			<Header
				text={texts.title}
				extra={(
					<>
						<Tooltip title={texts.transfer}>
							<Button
								aria-label="transfer"
								type="text"
								shape="circle"
								icon={<SwapOutlined />}
								onClick={() => setTransferOpen(true)}
							/>
						</Tooltip>
						<Tooltip title={texts.filtersToggle}>
							<Button
								aria-label="filters"
								type="text"
								shape="circle"
								icon={<FilterOutlined />}
								onClick={() => setFiltersOpen(open => !open)}
							/>
						</Tooltip>
						<Tooltip title={mode === 'cards' ? texts.listMode : texts.cardsMode}>
							<Button
								aria-label="mode"
								type="text"
								shape="circle"
								icon={mode === 'cards' ? <MenuOutlined /> : <AppstoreOutlined />}
								onClick={() => setMode(current => current === 'cards' ? 'list' : 'cards')}
							/>
						</Tooltip>
					</>
				)}
			/>
			<div
				className={filtersOpen ? 'lists-filters-reveal is-open' : 'lists-filters-reveal'}
				aria-hidden={!filtersOpen}
				inert={!filtersOpen}
			>
				<div className="lists-filters">
					<Select
						className="lists-filter"
						size="large"
						variant="borderless"
						options={categories}
						value={category}
						onChange={value => {
							const next = value as VehicleCategory
							const cached = cachedVehicles(load, next)

							setCategory(next)
							setTruckType('')
							setError(null)
							setFiles(cached ? sortVehicles(cached) : null)
						}}
					/>
					<Select
						className="lists-filter"
						size="large"
						variant="borderless"
						options={sources}
						value={source}
						onChange={value => setSource(value as VehicleSource)}
					/>
					<Select
						className="lists-filter"
						size="large"
						variant="borderless"
						disabled={category === 'trailers'}
						options={types}
						value={truckType}
						onChange={setTruckType}
					/>
					<Input
						className="lists-search"
						size="large"
						variant="borderless"
						allowClear
						placeholder={texts.search}
						value={search}
						onChange={event => setSearch(event.target.value)}
					/>
				</div>
			</div>
			<div className="lists-content" aria-busy={files === null}>
				{source === 'mods' && (
					<div className="lists-mods-button">
						<Button type="primary" onClick={() => setModsOpen(true)}>
							{texts.editMods}
						</Button>
					</div>
				)}
				{files === null
					? <ListsSkeleton mode={mode} />
					: visible.length === 0
						? (
							<Empty
								className="lists-empty"
								description={files.length === 0
									? (error ?? texts.noGameFiles)
									: source === 'mods' && !hasMods
										? modsTexts.noMods
										: texts.nothingFound}
							>
								{files.length === 0 && (
									<Button type="primary" loading={busy} onClick={() => void unpack()}>
										{texts.openArchive}
									</Button>
								)}
							</Empty>
						)
						: (
							<div className={mode === 'cards' ? 'lists-cards' : 'lists-rows'}>
								{visible.map(file => (
									<VehicleItem
										key={[file.name, file.dlc, file.modName].filter(Boolean).join('/')}
										file={file}
										category={category}
										mode={mode}
										name={vehicleName(file, gameTexts)}
										typeLabel={typeLabel(file.truckType)}
										favorite={favorites.has(file.name)}
										edited={edited.has(file.name)}
										search={search}
										texts={texts}
										onOpen={() => onOpen(file.name, category === 'trailers' ? 'trailer' : 'truck', file.modName)}
										onToggleFavorite={() => void toggleFavorite(file.name)}
										onExport={() => requestExport(file)}
										onImport={() => requestImport(file)}
										onReset={() => resetFile(file)}
									/>
								))}
							</div>
						)}
			</div>
			{importing && (
				<OperationProgressModal
					open
					title={texts.import}
					progress={importProgress.progress}
					cancellable={false}
					cancelText={operations.cancel}
					onCancel={() => {}}
					text={importProgress.progress
						? describeProgress(importProgress.progress, operations)
						: operations.archive}
				/>
			)}
			<ModsModal
				open={modsOpen}
				texts={modsTexts}
				closeText={texts.close}
				onClose={() => setModsOpen(false)}
				onChanged={modsChanged}
				client={mods}
			/>
			<EpfTransferModal
				open={transferOpen}
				category={category}
				load={transferLoad}
				gameTexts={gameTexts}
				texts={texts}
				epf={epfTexts}
				operations={operations}
				client={transfer}
				onClose={() => setTransferOpen(false)}
				onImported={imported => {
					// Импорт мог затронуть обе категории: сбрасываем их кэш по списку.
					for (const item of imported) {
						invalidateVehicles(load, item)
					}

					setReload(value => value + 1)
				}}
				onArchiveChanged={reportChanged}
			/>
			<EpfScopeDialog
				open={epfTarget !== null}
				title={epfTarget?.action === 'import' ? epfTexts.importTitle : epfTexts.exportTitle}
				texts={epfTexts}
				scope={epfScope}
				onScopeChange={setEpfScope}
				okText={epfTarget?.action === 'import' ? epfTexts.importAction : epfTexts.exportAction}
				cancelText={epfTexts.cancel}
				onOk={confirmScope}
				onCancel={() => setEpfTarget(null)}
			/>
		</div>
	)
}

/** Текст ошибки. */
function toMessage(reason: unknown): string {
	return reason instanceof Error ? reason.message : String(reason)
}
