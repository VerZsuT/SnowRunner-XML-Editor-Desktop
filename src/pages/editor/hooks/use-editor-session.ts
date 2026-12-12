/**
 * Сессия редактора: открытие документа, связанные файлы, аддоны и подписки.
 *
 * `DocumentSession` — мутабельные объекты: `revision` и `dirty` меняются внутри
 * класса. Поэтому каждая подписка увеличивает версию стора редактора
 * ({@link bumpEditor}), а страница подписана на неё и перерисовывает UI-снимок.
 */

import type { AddonFile, Truck, TruckAddon } from '@/api/bindings'
import type { DocumentClient, DocumentSession } from '@/api/documents'
import { DocumentSession as Session } from '@/api/documents'
import { bumpEditor } from '@/stores/editor'
import { pathKey } from '@/utilities/paths'
import type { MessageInstance } from 'antd/es/message/interface'
import { useCallback, useEffect, useRef, useState } from 'react'
import type { AddonDocument } from '../components/addons'
import type { RelatedDocument } from '../components/related'
import { loadRelated, reloadRelated } from '../components/related'
import { toMessage } from '../utilities'

/** Загруженный редактор. */
export interface EditorData {
	/** Документ трака. */
	session: DocumentSession

	/** Модель трака. */
	truck: Truck

	/** Открытые связанные документы. */
	related: RelatedDocument[]

	/** Открытые аддоны. */
	addons: AddonDocument[]
}

/** Параметры сессии редактора. */
export interface EditorSessionOptions {
	/** Имя файла трака без расширения. */
	name: string

	/** Вид документа: трак или прицеп. */
	kind: 'truck' | 'trailer'

	/** Мод, из которого открыт файл. */
	modName: string | null

	/** Клиент команд: подменяется в тестах. */
	client: DocumentClient

	/** Сообщения antd: ошибки открытия аддонов. */
	message: MessageInstance

	/** Смена документа: состояние прежнего документа сбрасывается. */
	onDocumentChange(): void

	/** Документ открыт: решения по внешним изменениям прежнего файла не действуют. */
	onDocumentOpened(): void
}

/** Состояние и действия сессии редактора. */
export interface EditorSessionResult {
	/** Открытый документ редактора. */
	data: EditorData | null

	/** Ошибка открытия документа. */
	error: string | null

	/** Все открытые сессии: основной документ, связанные, аддоны и скрытые. */
	sessions: DocumentSession[]

	/** Скрытые аддоны: открыты только для сброса. */
	hiddenAddons: DocumentSession[]

	/** Документы, изменённые импортом `.epf`, но не показанные в таблице. */
	hiddenImports: DocumentSession[]

	/** Ключ путей открытых документов для watcher. */
	watchKey: string

	/** Последняя показанная модель: для асинхронных обработчиков и watcher. */
	getData(): EditorData | null

	/** Запоминает скрытые аддоны. */
	setHiddenAddons(opened: DocumentSession[]): void

	/** Добавляет скрытые документы импорта `.epf`. */
	addHiddenImports(added: DocumentSession[]): void

	/** Закрывает скрытые аддоны, не записывая файлы, и очищает список. */
	closeHiddenAddons(): Promise<void>

	/** Закрывает скрытые после импорта документы, не записывая файлы. */
	closeHiddenImports(): Promise<void>

	/** Закрывает все открытые документы редактора. */
	closeAll(): Promise<void>

	/** Перечитывает указанные файлы и обновляет показанные модели. */
	reloadPaths(current: EditorData, changed: string[]): Promise<void>

	/** Открывает аддон трака; повторный выбор возвращает уже открытый. */
	openAddon(addon: AddonFile): Promise<void>

	/** Перечитывает модель затронутого документа: только его, без диска. */
	refreshDocument(docId: string): Promise<void>

	/** Перечитывает модели всех открытых документов после сброса и импорта `.epf`. */
	refreshAll(): Promise<void>

	/** Перечитывает модель трака после действия с аддонами. */
	refreshTruck(): Promise<void>
}

/** Открывает документ редактора и ведёт его сессии. */
export function useEditorSession({
	name,
	kind,
	modName,
	client,
	message,
	onDocumentChange,
	onDocumentOpened
}: EditorSessionOptions): EditorSessionResult {
	const [data, setData] = useState<EditorData | null>(null)
	const [error, setError] = useState<string | null>(null)
	const [hiddenAddons, setHiddenAddonsState] = useState<DocumentSession[]>([])
	const [hiddenImports, setHiddenImportsState] = useState<DocumentSession[]>([])
	const opening = useRef(new Set<string>())
	// Актуальная модель для обработчиков: подписки не пересоздаются на каждую правку.
	const dataRef = useRef<EditorData | null>(null)
	// Скрытые сессии нужны эффектам закрытия: смена документа и выход из редактора.
	const hiddenRef = useRef<DocumentSession[]>([])
	const hiddenImportsRef = useRef<DocumentSession[]>([])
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

	/** Добавляет скрытые документы импорта `.epf`. */
	function addHiddenImports(added: DocumentSession[]): void {
		setHiddenImportsState(current => [
			...current,
			...added.filter(session => !current.some(item => item.docId === session.docId))
		])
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
		onDocumentChange()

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
				onDocumentOpened()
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
	}, [client, identity, kind, modName, name, onDocumentChange, onDocumentOpened])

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
		const unsubscribers = opened.map(session => session.subscribe(bumpEditor))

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

	useEffect(() => {
		dataRef.current = data
	}, [data])

	const watchKey = data
		? [
			data.session.path,
			...data.related.map(item => item.session.path),
			...data.addons.map(item => item.session.path)
		].join('\u0000')
		: ''

	/** Последняя показанная модель: для асинхронных обработчиков и watcher. */
	const getData = useCallback(() => dataRef.current, [])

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

	/** Закрывает все открытые документы редактора. */
	async function closeAll(): Promise<void> {
		await Promise.all(sessions.map(async session => session.close(true).catch(() => false)))
		setHiddenAddonsState([])
		setHiddenImportsState([])
	}

	return {
		data,
		error,
		sessions,
		hiddenAddons,
		hiddenImports,
		watchKey,
		getData,
		setHiddenAddons,
		addHiddenImports,
		closeHiddenAddons,
		closeHiddenImports,
		closeAll,
		reloadPaths,
		openAddon,
		refreshDocument,
		refreshAll,
		refreshTruck
	}
}
