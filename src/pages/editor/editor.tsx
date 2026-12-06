import {
	ExportOutlined,
	FileTextOutlined,
	ImportOutlined,
	MenuFoldOutlined,
	MenuUnfoldOutlined,
	SaveOutlined,
	UndoOutlined
} from '@ant-design/icons'
import type {
	ActionResetReport,
	AddonFile,
	DefaultsReport,
	DefaultValue,
	EpfScope,
	GameTexts,
	SaveResult,
	Truck,
	TruckAddon
} from '@/api/bindings'
import { loadAddons } from '@/api/addons'
import { isArchiveChanged, isConflict } from '@/api/archive'
import type { DocumentClient, DocumentSession } from '@/api/documents'
import { DocumentSession as Session, documentClient } from '@/api/documents'
import { unmarkEdited } from '@/api/lists'
import { openPath } from '@/api/system'
import { loadGameTexts, translate } from '@/api/texts'
import { describeProgress } from '@/api/operations'
import { useArchiveGuard } from '@/components/archive-guard'
import { EpfScopeDialog } from '@/components/epf-scope'
import { Header } from '@/components/header'
import { OperationProgressModal, useOperationProgress } from '@/components/operation-progress'
import { useConfig } from '@/config'
import { open, save as saveFileDialog } from '@tauri-apps/plugin-dialog'
import { LOCALES } from '@/utilities/localization'
import { pathKey } from '@/utilities/paths'
import { formatString, prettyString } from '@/utilities/strings'
import { waitMinimum } from '@/utilities/timing'
import { App, Button, Dropdown, Menu, Result, Spin, Tooltip } from 'antd'
import type { MenuProps } from 'antd'
import { useCallback, useEffect, useReducer, useRef, useState } from 'react'
import type { ReactNode } from 'react'
import type { AddonDocument } from './components/addons'
import { hasModelActions } from './components/actions'
import { DefaultsProvider } from './components/defaults'
import type { DefaultsStore, DocumentDefaults } from './components/defaults'
import type { ExternalChangeFile } from './components/external-change'
import { ExternalChangeDialog } from './components/external-change'
import { DocumentRefreshProvider } from './components/refresh'
import type { RelatedDocument } from './components/related'
import { loadRelated } from './components/related'
import { ResetDialog } from './components/reset-dialog'
import type { ResetScope } from './components/reset-dialog'
import { TrailerTable } from './components/trailer-table'
import { TruckTable } from './components/truck-table'
import { texts } from './texts'
import './editor.scss'

/** Загруженный редактор. */
interface EditorData {
	/** Документ трака. */
	session: DocumentSession

	/** Модель трака. */
	truck: Truck

	/** Открытые связанные документы. */
	related: RelatedDocument[]

	/** Открытые аддоны. */
	addons: AddonDocument[]
}

/** До какого времени события watcher игнорируются: своё сохранение тоже меняет файлы. */
let suppressWatcherUntil = 0

/** Обычная пауза после своей записи: watcher успевает прислать событие. */
const WATCH_SUPPRESSION = 1_500

/**
 * Пауза на всё время сохранения: пересборка большого архива длится дольше.
 * События за это время не выбрасываются, а проверяются после сохранения.
 */
const SAVE_WATCH_SUPPRESSION = Number.POSITIVE_INFINITY

/** Задержка повторной проверки событий, пришедших во время своей записи. */
const WATCH_RECHECK_DELAY = 500

/** Сколько от начала сохранения события его файлов считаются своей записью. */
const OWN_WRITE_GRACE = 3_000

/**
 * Ключи файлов, записанных последним сохранением, и время его начала: документы
 * пишутся в первые мгновения, а пересборка архива может идти минутами.
 */
let savedWrites: { paths: Set<string>, startedAt: number } | null = null

/** Минимальное время показа окна сохранения: короткая запись не должна мигать. */
const SAVE_MODAL_MIN_MS = 500

/** По умолчанию в диалоге сброса включены все области. */
const DEFAULT_RESET_SCOPE: ResetScope = {
	main: true,
	related: true,
	addons: true,
	actions: true
}

/** По умолчанию в диалоге состава `.epf` включены все разделы. */
const DEFAULT_EPF_SCOPE: EpfScope = {
	main: true,
	related: true,
	addons: true,
	actions: true
}

/** Откладывает реакцию на события watcher. */
function suppressWatcher(ms = WATCH_SUPPRESSION): void {
	suppressWatcherUntil = Date.now() + ms
}

/** Параметры страницы редактора. */
export interface EditorPageProps {
	/** Имя файла трака без расширения. */
	name: string

	/** Вид документа: трак или прицеп. */
	kind?: 'truck' | 'trailer'

	/** Мод, из которого открыт файл. */
	modName?: string | null

	/** Вернуться к списку. */
	onBack(): void

	/** Клиент команд: подменяется в тестах. */
	client?: DocumentClient

	/** Загрузчик игровых переводов: подменяется в тестах. */
	texts?(): Promise<GameTexts>

	/** Файлы сохранены: списки должны перечитать имена и метки. */
	onSaved?(): void
}

/** Страница редактора трака. */
export function EditorPage({
	name,
	kind = 'truck',
	modName = null,
	onBack,
	client = documentClient,
	texts: loadTexts = loadGameTexts,
	onSaved
}: EditorPageProps) {
	const { message, modal } = App.useApp()
	const config = useConfig()
	const { readOnly, reportChanged } = useArchiveGuard()
	const operations = LOCALES[config.lang].operations
	const epfTexts = LOCALES[config.lang].epf
	const externalTexts = LOCALES[config.lang].editor.externalChange
	const saveProgress = useOperationProgress(['saveDocuments'])
	const [data, setData] = useState<EditorData | null>(null)
	const [menuOpen, setMenuOpen] = useState(false)
	const [error, setError] = useState<string | null>(null)
	const [busy, setBusy] = useState(false)
	const [saving, setSaving] = useState(false)
	const [external, setExternal] = useState<{ files: ExternalChangeFile[], paths: string[] } | null>(null)
	// Файл перечитан после правки извне: память совпала с диском, но архив ещё не
	// пересобран. Это не `dirty` документа, поэтому флаг ведётся отдельно: сохранение
	// должно быть доступно, иначе внешняя правка не попадёт в `.pak`.
	const [externalDirty, setExternalDirty] = useState(false)
	// Файлы, изменения которых пользователь решил не перечитывать: события watcher
	// по ним игнорируются до сохранения, перечитывания или закрытия редактора.
	const [ignoredPaths, setIgnoredPaths] = useState<Set<string>>(() => new Set())
	const [gameTexts, setGameTexts] = useState<GameTexts | null>(null)
	const [defaults, setDefaults] = useState<DefaultsStore>({})
	// Скрытые аддоны: открыты только для сброса, в группе «Содержимое аддонов» их нет.
	const [hiddenAddons, setHiddenAddonsState] = useState<DocumentSession[]>([])
	// Документы, изменённые импортом `.epf`, но не показанные в таблице: аддоны
	// и связанные файлы, которые пользователь не открывал. Входят в `sessions`,
	// поэтому участвуют в `dirty`, сохранении и закрытии редактора.
	const [hiddenImports, setHiddenImportsState] = useState<DocumentSession[]>([])
	const [resetOpen, setResetOpen] = useState(false)
	const [resetScope, setResetScope] = useState<ResetScope>({ ...DEFAULT_RESET_SCOPE })
	const [resetBusy, setResetBusy] = useState(false)
	const [epfAction, setEpfAction] = useState<'import' | 'export' | null>(null)
	const [epfScope, setEpfScope] = useState<EpfScope>({ ...DEFAULT_EPF_SCOPE })
	const [, forceRender] = useReducer((value: number) => value + 1, 0)
	const opening = useRef(new Set<string>())
	// Актуальная модель для обработчиков: подписки не пересоздаются на каждую правку.
	const dataRef = useRef<EditorData | null>(null)
	// Скрытые сессии нужны эффектам закрытия: смена документа и выход из редактора.
	const hiddenRef = useRef<DocumentSession[]>([])
	const hiddenImportsRef = useRef<DocumentSession[]>([])
	// Метка «изменён» снята после полного сброса: после сохранения снимаем повторно.
	const pendingUnmark = useRef<{ name: string, revision: number } | null>(null)
	const identity = `${kind}:${name}:${modName ?? ''}`
	const identityRef = useRef(identity)
	const sessions = data
		? [
			data.session,
			...data.related.map(item => item.session),
			...data.addons.map(item => item.session),
			...hiddenAddons,
			...hiddenImports
		]
		: [...hiddenAddons, ...hiddenImports]

	/** Закрывает открытые документы, которых нет в показанной модели. */
	function closeUnused(opened: DocumentSession[]): void {
		const current = dataRef.current
		const shown = new Set(current
			? [
				current.session,
				...current.related.map(item => item.session),
				...current.addons.map(item => item.session)
			].map(session => session.docId)
			: [])

		for (const session of opened) {
			if (shown.has(session.docId)) {
				continue
			}

			void session.close(true).catch(() => false)
		}
	}

	/** Запоминает скрытые аддоны. */
	function setHiddenAddons(opened: DocumentSession[]): void {
		setHiddenAddonsState(opened)
	}

	/** Закрывает скрытые аддоны, не записывая файлы, и очищает список. */
	async function closeHiddenAddons(): Promise<void> {
		const opened = hiddenAddons

		setHiddenAddons([])
		await Promise.all(opened.map(session => session.close(true).catch(() => false)))
	}

	/** Закрывает скрытые после импорта документы, не записывая файлы. */
	async function closeHiddenImports(): Promise<void> {
		const opened = hiddenImports

		setHiddenImportsState([])
		await Promise.all(opened.map(session => session.close(true).catch(() => false)))
	}

	// Закрытие и смена документа выполняются в эффектах: им нужен актуальный список.
	useEffect(() => {
		hiddenRef.current = hiddenAddons
	}, [hiddenAddons])

	useEffect(() => {
		hiddenImportsRef.current = hiddenImports
	}, [hiddenImports])

	useEffect(() => {
		let cancelled = false
		const sameTruck = identityRef.current === identity

		identityRef.current = identity

		// Прежний документ: скрытые аддоны иначе остались бы в реестре Rust без окна.
		for (const session of hiddenRef.current) {
			void session.close(true).catch(() => false)
		}

		for (const session of hiddenImportsRef.current) {
			void session.close(true).catch(() => false)
		}

		hiddenRef.current = []
		hiddenImportsRef.current = []
		// Смена документа: скрытые сессии закрываются, их состояние сбрасывается.
		// oxlint-disable-next-line react/set-state-in-effect
		setHiddenAddonsState([])
		// oxlint-disable-next-line react/set-state-in-effect
		setHiddenImportsState([])
		pendingUnmark.current = null
		setResetOpen(false)

		void (async () => {
			let session: DocumentSession | null = null
			let opened: DocumentSession[] = []

			try {
				const current = await Session.open(kind, name, client, modName)

				session = current

				const truck = await current.readTruck()
				const related = await loadRelated(client, truck, current.modName)

				opened = [current, ...related.map(item => item.session)]

				if (cancelled) {
					closeUnused(opened)

					return
				}

				// Другой документ: решения по прежнему изменению больше не действуют.
				setIgnoredPaths(new Set())
				setExternal(null)
				setExternalDirty(false)
				setData(previous => ({
					session: current,
					truck,
					related,
					addons: sameTruck ? previous?.addons ?? [] : []
				}))
				setError(null)
			} catch (reason) {
				// Открытый, но не показанный документ иначе остался бы в Rust.
				closeUnused(opened.length > 0 ? opened : session ? [session] : [])

				if (!cancelled) {
					setData(null)
					setError(toMessage(reason))
				}
			}
		})()

		return () => {
			cancelled = true
		}
	}, [client, identity, kind, modName, name])

	useEffect(() => {
		const opened = data
			? [
				data.session,
				...data.related.map(item => item.session),
				...data.addons.map(item => item.session),
				...hiddenAddons,
				...hiddenImports
			]
			: [...hiddenAddons, ...hiddenImports]
		const unsubscribers = opened.map(session => session.subscribe(forceRender))

		return () => {
			for (const unsubscribe of unsubscribers) {
				unsubscribe()
			}
		}
	}, [data, hiddenAddons, hiddenImports])

	// Закрытие редактора: скрытые аддоны закрываются без записи файлов.
	useEffect(() => () => {
		for (const session of hiddenRef.current) {
			void session.close(true).catch(() => false)
		}

		for (const session of hiddenImportsRef.current) {
			void session.close(true).catch(() => false)
		}

		hiddenRef.current = []
		hiddenImportsRef.current = []
	}, [])

	const watchKey = data
		? [
			data.session.path,
			...data.related.map(item => item.session.path),
			...data.addons.map(item => item.session.path)
		].join('\u0000')
		: ''

	/** Перечитывает указанные файлы и обновляет показанные модели. */
	const reloadPaths = useCallback(async (current: EditorData, changed: string[]) => {
		// Пути сравниваются по ключу: у события watcher слэши обратные, а у документа
		// из Rust — как в записи zip, поэтому строки не совпадают буквально.
		const keys = new Set(changed.map(pathKey))

		if (keys.has(pathKey(current.session.path))) {
			await current.session.reset()

			const truck = await current.session.readTruck()

			setData(previous => previous ? { ...previous, truck } : previous)
		}

		for (const item of current.related) {
			if (!keys.has(pathKey(item.session.path))) {
				continue
			}

			await item.session.reset()

			const updated = await reloadRelated(item)

			setData(previous => previous
				? {
					...previous,
					related: previous.related.map(doc => doc.session.docId === updated.session.docId
						? updated
						: doc)
				}
				: previous)
		}

		for (const item of current.addons) {
			if (!keys.has(pathKey(item.session.path))) {
				continue
			}

			await item.session.reset()

			const model = await item.session.readAddon()

			setData(previous => previous
				? {
					...previous,
					addons: previous.addons.map(doc => doc.session.docId === item.session.docId
						? { ...doc, model }
						: doc)
				}
				: previous)
		}
	}, [])

	useEffect(() => {
		dataRef.current = data
	}, [data])

	// Файлы могли изменить во внешнем редакторе: перечитываем модели без потери окна.
	useEffect(() => {
		if (!watchKey || !client.watch) {
			return
		}

		const paths = watchKey.split('\u0000')
		let stop: (() => void) | undefined
		let disposed = false
		// События, пришедшие во время своей записи: не выбрасываем, а повторяем
		// проверку после паузы — внешняя правка во время сохранения иначе
		// осталась бы незамеченной до следующего изменения файла.
		const pending = new Map<string, number>()
		let timer: ReturnType<typeof setTimeout> | null = null

		/** Повторная проверка отложенных событий, когда пауза закончится. */
		function scheduleCheck(): void {
			if (disposed || timer !== null) {
				return
			}

			const wait = Math.min(Math.max(suppressWatcherUntil - Date.now(), 0), WATCH_RECHECK_DELAY)

			timer = setTimeout(() => {
				timer = null

				if (disposed) {
					return
				}

				// Сохранение ещё идёт: ждём дальше, ничего не теряя.
				if (Date.now() < suppressWatcherUntil) {
					scheduleCheck()

					return
				}

				const own = savedWrites
				const changed = [...pending.entries()]
					.filter(([path, arrived]) => (
						!own
						|| !own.paths.has(pathKey(path))
						|| arrived > own.startedAt + OWN_WRITE_GRACE
					))
					.map(([path]) => path)

				pending.clear()

				if (changed.length > 0) {
					void refresh(changed)
				}
			}, wait + 50)
		}

		async function refresh(changed: string[]) {
			if (Date.now() < suppressWatcherUntil) {
				const now = Date.now()

				for (const path of changed) {
					pending.set(path, now)
				}

				scheduleCheck()

				return
			}

			const current = dataRef.current

			if (!current) {
				return
			}

			const relevant = changed.filter(path => !ignoredPaths.has(pathKey(path)))

			if (relevant.length === 0) {
				return
			}

			const keys = new Set(relevant.map(pathKey))
			const opened = [
				current.session,
				...current.related.map(item => item.session),
				...current.addons.map(item => item.session)
			]
			const dirty = opened.filter(session => session.dirty && keys.has(pathKey(session.path)))
			const clean = relevant.filter(path => !dirty.some(session => pathKey(session.path) === pathKey(path)))

			// Решение по изменённым файлам принимает пользователь: правки не теряются.
			if (dirty.length > 0) {
				setExternal(previous => {
					const files = [...(previous?.files ?? [])]

					for (const session of dirty) {
						if (!files.some(file => file.path === session.path)) {
							files.push({ name: session.name, path: session.path })
						}
					}

					return { files, paths: files.map(file => file.path) }
				})
			}

			if (clean.length === 0) {
				return
			}

			try {
				await reloadPaths(current, clean)
				// Перечитывание сбрасывает dirty, но на диске файл уже другой:
				// без флага кнопка сохранения осталась бы заблокированной.
				setExternalDirty(true)
			} catch (reason) {
				message.error(toMessage(reason))
			}
		}

		void client.watch(paths, changed => void refresh(changed))
			.then(unsubscribe => {
				if (disposed) {
					unsubscribe()
				} else {
					stop = unsubscribe
				}
			})
			.catch(() => {
				// Watcher не обязателен: без него остаётся ручное перечитывание.
			})

		return () => {
			disposed = true
			stop?.()

			if (timer !== null) {
				clearTimeout(timer)
			}
		}
	}, [client, ignoredPaths, message, reloadPaths, watchKey])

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

	const dirty = externalDirty || sessions.some(session => session.dirty)
	const title = getTitle(data, name, gameTexts)

	/** Открывает аддон трака; повторный выбор возвращает уже открытый. */
	async function openAddon(addon: AddonFile) {
		if (!data || data.addons.some(item => item.addon.path === addon.path)) {
			return
		}

		if (opening.current.has(addon.path)) {
			return
		}

		// Аддон уже изменён импортом `.epf`: сессия скрытая, переносим её в таблицу.
		const imported = hiddenImports.find(session => session.path === addon.path)

		if (imported) {
			opening.current.add(addon.path)

			try {
				const model = await imported.readAddon()

				setHiddenImportsState(hiddenImports.filter(session => session !== imported))
				setData(previous => {
					if (!previous || previous.addons.some(item => item.addon.path === addon.path)) {
						return previous
					}

					return {
						...previous,
						addons: [...previous.addons, { addon, session: imported, model }]
					}
				})
			} catch (reason) {
				message.error(toMessage(reason))
			} finally {
				opening.current.delete(addon.path)
			}

			return
		}

		// Скрыто сброшенный аддон уже открыт: переносим сессию без второго openAt.
		const hidden = hiddenAddons.find(session => session.path === addon.path)

		if (hidden) {
			opening.current.add(addon.path)

			try {
				const model = await hidden.readAddon()

				setHiddenAddons(hiddenAddons.filter(session => session !== hidden))
				setData(previous => {
					if (!previous || previous.addons.some(item => item.addon.path === addon.path)) {
						return previous
					}

					return {
						...previous,
						addons: [...previous.addons, { addon, session: hidden, model }]
					}
				})
			} catch (reason) {
				message.error(toMessage(reason))
			} finally {
				opening.current.delete(addon.path)
			}

			return
		}

		opening.current.add(addon.path)

		try {
			const session = await Session.openAt(addon.path, client)
			const model = await session.readAddon()

			setData(previous => {
				if (!previous || previous.addons.some(item => item.addon.path === addon.path)) {
					return previous
				}

				return {
					...previous,
					addons: [...previous.addons, { addon, session, model }]
				}
			})
		} finally {
			opening.current.delete(addon.path)
		}
	}

	/** Перечитывает модель открытого аддона после правки его дерева. */
	const refreshAddon = useCallback(async (doc: AddonDocument): Promise<TruckAddon | null> => {
		const model = await doc.session.readAddon()

		setData(previous => previous
			? {
				...previous,
				addons: previous.addons.map(item => item.session.docId === doc.session.docId
					? { ...item, model }
					: item)
			}
			: previous)

		return model
	}, [])

	/** Перечитывает модель затронутого документа: только его, без диска. */
	const refreshDocument = useCallback(async (docId: string) => {
		if (!data) {
			return
		}

		const current = data

		if (current.session.docId === docId) {
			const truck = await current.session.readTruck()

			setData(previous => previous ? { ...previous, truck } : previous)

			return
		}

		const related = current.related.find(item => item.session.docId === docId)

		if (related) {
			const updated = await reloadRelated(related)

			setData(previous => previous
				? {
					...previous,
					related: previous.related.map(item => item.session.docId === docId
						? updated
						: item)
				}
				: previous)

			return
		}

		const addon = current.addons.find(item => item.session.docId === docId)

		if (addon) {
			await refreshAddon(addon)
		}
	}, [data, refreshAddon])

	/** Перечитывает модели всех открытых документов после сброса и импорта `.epf`. */
	const refreshAll = useCallback(async () => {
		if (!data) {
			return
		}

		const current = data

		const truck = await current.session.readTruck()
		const related = await Promise.all(current.related.map(reloadRelated))
		const addons = await Promise.all(current.addons.map(async item => ({
			...item,
			model: await item.session.readAddon()
		})))

		setData(previous => {
			if (!previous) {
				return previous
			}

			const relatedByDoc = new Map(related.map(item => [item.session.docId, item]))
			const addonsByDoc = new Map(addons.map(item => [item.session.docId, item]))

			return {
				...previous,
				truck,
				related: previous.related.map(item => relatedByDoc.get(item.session.docId) ?? item),
				addons: previous.addons.map(item => addonsByDoc.get(item.session.docId) ?? item)
			}
		})
	}, [data])

	/** Перечитывает модель трака после действия с аддонами. */
	async function refreshTruck() {
		if (!data) {
			return
		}

		const truck = await data.session.readTruck()

		setData(previous => previous ? { ...previous, truck } : previous)
	}

	async function save() {
		// Клик по сохранению в режиме чтения снова показывает окно, а не пишет файлы.
		if (readOnly) {
			reportChanged()

			return
		}

		suppressWatcher(SAVE_WATCH_SUPPRESSION)
		setIgnoredPaths(new Set())
		setExternal(null)
		const started = Date.now()

		setBusy(true)
		setSaving(true)
		saveProgress.reset()

		try {
			// force=true важен и для повтора после ошибки пересборки архива:
			// документы уже записаны, dirty в Rust снят, и обычный saveAll
			// не стал бы пересобирать архив.
			const saved = await client.saveAll(true)

			// События по этим файлам в начале записи — своя запись, а не внешняя правка.
			savedWrites = {
				paths: new Set(saved.map(entry => pathKey(entry.path))),
				startedAt: started
			}

			// saveAll сохраняет документы в Rust, минуя сессии: без этого
			// звёздочка несохранённых правок осталась бы после записи.
			for (const session of sessions) {
				const item = saved.find(entry => entry.docId === session.docId)

				if (item) {
					session.markSaved(item.revision)
				}
			}

			// Архив пересобран: внешняя правка, перечитанная с диска, в нём.
			setExternalDirty(false)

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
		} finally {
			// Пауза кончилась и после ошибки: иначе watcher молчал бы лишнюю минуту.
			suppressWatcher()
		}

		// Короткая запись не должна мигать окном: сообщение уже показано.
		await waitMinimum(started, SAVE_MODAL_MIN_MS)

		setBusy(false)
		setSaving(false)
		forceRender()
	}

	/** Экспортирует параметры трака в файл `.epf`. */
	async function exportEpf(scope: EpfScope) {
		if (!data) {
			return
		}

		const path = await saveFileDialog({
			defaultPath: `${name}.epf`,
			filters: [{ name: 'EPF', extensions: ['epf'] }]
		})

		if (!path) {
			return
		}

		setBusy(true)

		try {
			const report = await data.session.exportEpf(path, scope)

			message.success(formatString(
				epfTexts.exported,
				'1',
				String(report.attributes),
				String(report.related),
				String(report.addons)
			))
		} catch (reason) {
			message.error(toMessage(reason))
		}

		setBusy(false)
	}

	/**
	 * Импортирует параметры в трак и перечитывает модель; файл пишется сохранением.
	 *
	 * Документы, уже показанные в редакторе, получают новую версию через
	 * `sync`; изменённые, но не открытые аддоны и связанные файлы попадают
	 * в `hiddenImports` и сохраняются общей кнопкой сохранения.
	 */
	async function importEpf(scope: EpfScope) {
		if (!data) {
			return
		}

		if (readOnly) {
			reportChanged()

			return
		}

		const path = await open({
			multiple: false,
			directory: false,
			filters: [{ name: 'EPF', extensions: ['epf'] }]
		})

		if (typeof path !== 'string') {
			return
		}

		setBusy(true)

		try {
			// Импорт меняет только память: на диск файл попадает обычным сохранением.
			const report = await data.session.importEpf(path, scope, false)
			const known = new Map(sessions.map(session => [session.docId, session]))
			const added: DocumentSession[] = []

			for (const document of report.documents) {
				const info = document.info
				const session = known.get(info.docId)

				if (session) {
					// Сервер импортировал документ: версия в очереди правок устарела.
					session.sync({ revision: info.revision, dirty: info.dirty })

					continue
				}

				const created = new Session(info, client)

				known.set(info.docId, created)
				added.push(created)
			}

			if (added.length > 0) {
				setHiddenImportsState(current => [
					...current,
					...added.filter(session => !current.some(item => item.docId === session.docId))
				])
			}

			await refreshAll()
			message.success(formatString(
				epfTexts.imported,
				'1',
				String(report.attributes),
				String(report.related),
				String(report.addons),
				String(report.actions)
			))

			if (report.missingRelated > 0) {
				message.warning(formatString(epfTexts.missingRelated, String(report.missingRelated)))
			}

			if (report.missingAddons > 0) {
				message.warning(formatString(epfTexts.missingAddons, String(report.missingAddons)))
			}
		} catch (reason) {
			if (isArchiveChanged(reason)) {
				reportChanged()
			} else {
				message.error(toMessage(reason))
			}
		}

		setBusy(false)
		forceRender()
	}

	/** Открывает диалог состава `.epf` перед системным диалогом файла. */
	function openEpf(action: 'import' | 'export') {
		// Импорт в режиме чтения сразу показывает, что запись в архив запрещена.
		if (action === 'import' && readOnly) {
			reportChanged()

			return
		}

		setEpfScope({ ...DEFAULT_EPF_SCOPE })
		setEpfAction(action)
	}

	/** Подтверждение состава: системный диалог файла и операция. */
	function confirmEpf() {
		const action = epfAction
		const scope = epfScope

		setEpfAction(null)

		if (action === 'export') {
			void exportEpf(scope)
		} else if (action === 'import') {
			void importEpf(scope)
		}
	}

	/** Оставляет правки: события этих путей игнорируются до сохранения. */
	function keepExternal() {
		setIgnoredPaths(previous => {
			const next = new Set(previous)

			for (const path of external?.paths ?? []) {
				next.add(pathKey(path))
			}

			return next
		})
		setExternal(null)
	}

	/** Перечитывает изменённые файлы с диска: несохранённые правки теряются. */
	function reloadExternal() {
		const paths = external?.paths ?? []
		const current = dataRef.current

		setExternal(null)

		if (!current || paths.length === 0) {
			return
		}

		void reloadPaths(current, paths).then(
			() => setExternalDirty(true),
			(reason: unknown) => message.error(toMessage(reason))
		)
	}

	async function close() {
		setIgnoredPaths(new Set())
		setExternal(null)
		await Promise.all(sessions.map(async session => session.close(true).catch(() => false)))
		setHiddenAddons([])
		setHiddenImportsState([])
		pendingUnmark.current = null
		onBack()
	}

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
		suppressWatcher(2000)
		setIgnoredPaths(new Set())
		setExternal(null)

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

			pendingUnmark.current = pending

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

	function openFile(session: DocumentSession) {
		void openPath(session.path).catch((reason: unknown) => message.error(toMessage(reason)))
	}

	const fileGroups = data
		? [
			{ key: 'main', label: texts.main, sessions: [data.session] },
			{
				key: 'engines',
				label: texts.engines,
				sessions: data.related.filter(item => item.kind === 'engines').map(item => item.session)
			},
			{
				key: 'gearboxes',
				label: texts.gearboxes,
				sessions: data.related.filter(item => item.kind === 'gearboxes').map(item => item.session)
			},
			{
				key: 'suspensions',
				label: texts.suspensions,
				sessions: data.related.filter(item => item.kind === 'suspensions').map(item => item.session)
			},
			{
				key: 'wheels',
				label: texts.wheels,
				sessions: data.related.filter(item => item.kind === 'wheels').map(item => item.session)
			},
			{
				key: 'winches',
				label: texts.winches,
				sessions: data.related.filter(item => item.kind === 'winches').map(item => item.session)
			}
		].filter(group => group.sessions.length > 0)
		: []

	const items: MenuProps['items'] = [
		{
			key: 'reset',
			label: menuLabel(texts.reset, <UndoOutlined />),
			disabled: !data,
			onClick: openReset
		},
		{
			key: 'export',
			label: menuLabel(texts.exportEpf, <ExportOutlined />),
			disabled: !data,
			onClick: () => openEpf('export')
		},
		{
			key: 'import',
			label: menuLabel(texts.importEpf, <ImportOutlined />),
			disabled: !data,
			onClick: () => openEpf('import')
		}
	]

	if (config.advancedMode && fileGroups.length > 0) {
		items.push({ type: 'divider' })
		items.push({
			key: 'files',
			label: texts.files,
			children: fileGroups.map(group => ({
				key: `files-${group.key}`,
				label: group.label,
				children: group.sessions.map(session => ({
					key: `file-${session.path}`,
					label: menuLabel(fileName(session.path), <FileTextOutlined />),
					onClick: () => openFile(session)
				}))
			}))
		})
	}

	return (
		<div className="editor-page">
			<Header
				text={title}
				withBack
				onBack={back}
				extra={(
					<>
						<Dropdown
							menu={{ items }}
							placement="bottomRight"
							trigger={['click']}
							open={menuOpen}
							onOpenChange={setMenuOpen}
						>
							<Button
								aria-label="editor-menu"
								className="editor-page-button"
								type="text"
								shape="circle"
								icon={menuOpen ? <MenuUnfoldOutlined /> : <MenuFoldOutlined />}
							/>
						</Dropdown>
						<div className="editor-save">
							<Tooltip title={texts.save}>
								<Button
									aria-label="save"
									className="editor-page-button"
									type="text"
									shape="circle"
									loading={busy}
									disabled={!data || !dirty}
									icon={<SaveOutlined />}
									onClick={() => void save()}
								/>
							</Tooltip>
							{dirty && (
								<span
									className="editor-page-dirty"
									aria-label="unsaved"
									title={texts.unsaved}
								>
									*
								</span>
							)}
						</div>
					</>
				)}
			/>

			<div className="editor-page-content">
				<DocumentRefreshProvider value={refreshDocument}>
					<DefaultsProvider values={defaults}>
						{error
						? (
							<Result
								status="error"
								title={texts.loadError}
								subTitle={error}
								extra={<Button onClick={back}>{texts.close}</Button>}
							/>
						)
						: data
							? kind === 'trailer'
								? (
									<TrailerTable
										session={data.session}
										truck={data.truck}
									/>
								)
								: (
									<TruckTable
										session={data.session}
										truck={data.truck}
										related={data.related}
										addons={data.addons}
										gameTexts={gameTexts}
										onOpenAddon={openAddon}
										onRefresh={refreshTruck}
									/>
								)
								: (
									<div className="editor-page-loading">
										<Spin size="large" />
									</div>
								)}
					</DefaultsProvider>
				</DocumentRefreshProvider>
			</div>

			{saving && (
				<OperationProgressModal
					open
					title={operations.save}
					progress={saveProgress.progress}
					cancellable={false}
					cancelText={operations.cancel}
					onCancel={() => {}}
					text={saveProgress.progress
						? describeProgress(saveProgress.progress, operations)
						: operations.archive}
				/>
			)}
			<ResetDialog
				open={resetOpen}
				scope={resetScope}
				hasRelated={Boolean(data && data.related.length > 0)}
				hasActions={kind !== 'trailer'}
				busy={resetBusy}
				texts={texts}
				onChange={setResetScope}
				onConfirm={() => void confirmReset()}
				onCancel={() => setResetOpen(false)}
			/>
			<EpfScopeDialog
				open={epfAction !== null}
				title={epfAction === 'import' ? epfTexts.importTitle : epfTexts.exportTitle}
				texts={epfTexts}
				scope={epfScope}
				onScopeChange={setEpfScope}
				okText={epfAction === 'import' ? epfTexts.importAction : epfTexts.exportAction}
				cancelText={epfTexts.cancel}
				onOk={confirmEpf}
				onCancel={() => setEpfAction(null)}
			/>
			{external && (
				<ExternalChangeDialog
					open
					files={external.files}
					texts={externalTexts}
					onReload={reloadExternal}
					onKeep={keepExternal}
				/>
			)}
		</div>
	)
}

/** Пункт меню с иконкой справа, как в 1.4.0. */
function menuLabel(text: string, icon: ReactNode) {
	return (
		<span className="editor-menu-item">
			<span>{text}</span>
			{icon}
		</span>
	)
}

/** Имя файла с расширением. */
function fileName(path: string): string {
	return path.split(/[\\/]/).pop() ?? path
}

/** Перечитывает модель связанного документа после изменения файла. */
async function reloadRelated(doc: RelatedDocument): Promise<RelatedDocument> {
	switch (doc.kind) {
		case 'engines':
			return { ...doc, models: await doc.session.readEngines() }
		case 'gearboxes':
			return { ...doc, models: await doc.session.readGearboxes() }
		case 'suspensions':
			return { ...doc, models: await doc.session.readSuspensions() }
		case 'winches':
			return { ...doc, models: await doc.session.readWinches() }
		case 'wheels':
			return { ...doc, model: await doc.session.readWheels() }
	}
}

/** Заголовок редактора: перевод имени из UI-блока, ключ или имя файла. */
function getTitle(data: EditorData | null, name: string, texts: GameTexts | null): string {
	const uiDesc = data?.truck.gameData?.uiDesc
	const uiName = uiDesc?.defaultRegion?.uiName ?? uiDesc?.uiName
	const key = uiName ? uiName.value ?? uiName.defaultValue : null

	return translate(texts, key, data?.session.modName)
		?? (key ? String(key) : prettyString(name).toUpperCase())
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

/** Текст ошибки. */
function toMessage(reason: unknown): string {
	return reason instanceof Error ? reason.message : String(reason)
}
