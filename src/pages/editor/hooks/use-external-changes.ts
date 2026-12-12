/**
 * Внешние изменения файлов редактора: watcher, окно решения и «Оставить моё».
 *
 * Своя запись сюда не доходит: Rust отбрасывает события о записанных им файлах
 * по содержимому (CRC32 + размер), поэтому временных окон ожидания в интерфейсе
 * нет. Решение пользователя «Оставить моё» живёт отдельно — это не различение
 * своих записей, а выбор не перечитывать файл.
 */

import type { DocumentClient } from '@/api/documents'
import { pathKey } from '@/utilities/paths'
import type { MessageInstance } from 'antd/es/message/interface'
import { useCallback, useEffect, useRef, useState } from 'react'
import type { ExternalChangeFile } from '../components/external-change'
import { toMessage } from '../utilities'
import type { EditorData } from './use-editor-session'

/** Изменённые файлы, по которым нужно решение пользователя. */
export interface ExternalChange {
	/** Изменённые документы. */
	files: ExternalChangeFile[]

	/** Пути изменённых документов. */
	paths: string[]
}

/** Параметры хука внешних изменений. */
export interface ExternalChangesOptions {
	/** Клиент команд: подменяется в тестах. */
	client: DocumentClient

	/** Ключ путей открытых документов для watcher. */
	watchKey: string

	/** Последняя показанная модель: для асинхронного обработчика watcher. */
	getData(): EditorData | null

	/** Перечитывает указанные файлы и обновляет показанные модели. */
	reloadPaths(current: EditorData, changed: string[]): Promise<void>

	/** Сообщения antd: ошибки перечитывания. */
	message: MessageInstance

	/** Открытый документ: решения по прежнему файлу не действуют. */
	docId: string | null
}

/** Состояние и действия по внешним изменениям. */
export interface ExternalChangesResult {
	/** Изменённые файлы с несохранёнными правками; `null` — окно закрыто. */
	external: ExternalChange | null

	/** Файл перечитан с диска, но архив ещё не пересобран. */
	externalDirty: boolean

	/** Закрывает окно и сбрасывает решения «Оставить моё». */
	resetExternal(): void

	/** Сбрасывает всё, включая флаг перечитывания: смена документа. */
	resetAll(): void

	/** Архив пересобран: внешняя правка, перечитанная с диска, в нём. */
	markExternalSaved(): void

	/** Оставляет правки: события этих путей игнорируются до сохранения. */
	keepExternal(): void

	/** Перечитывает изменённые файлы с диска: несохранённые правки теряются. */
	reloadExternal(): void
}

/**
 * Следит за файлами открытых документов и ведёт решения по внешним правкам.
 * @param options Клиент, ключ путей и актуальная модель.
 * @returns Состояние и действия.
 */
export function useExternalChanges({
	client,
	watchKey,
	getData,
	reloadPaths,
	message,
	docId
}: ExternalChangesOptions): ExternalChangesResult {
	const [external, setExternal] = useState<ExternalChange | null>(null)
	// Файл перечитан после правки извне: память совпала с диском, но архив ещё не
	// пересобран. Это не `dirty` документа, поэтому флаг ведётся отдельно: сохранение
	// должно быть доступно, иначе внешняя правка не попадёт в `.pak`.
	const [externalDirty, setExternalDirty] = useState(false)
	// Файлы, изменения которых пользователь решил не перечитывать: события watcher
	// по ним игнорируются до сохранения, перечитывания или закрытия редактора.
	const [ignoredPaths, setIgnoredPaths] = useState<Set<string>>(() => new Set())
	// Документ, для которого действуют текущие решения.
	const opened = useRef<string | null>(null)

	/** Окно закрыто: решения «Оставить моё» прежнего файла больше не нужны. */
	const resetExternal = useCallback(() => {
		setIgnoredPaths(new Set())
		setExternal(null)
	}, [])

	/** Смена документа: не действуют ни окно, ни перечитывание прежнего файла. */
	const resetAll = useCallback(() => {
		resetExternal()
		setExternalDirty(false)
	}, [resetExternal])

	/** Архив пересобран: внешняя правка, перечитанная с диска, в нём. */
	const markExternalSaved = useCallback(() => {
		setExternalDirty(false)
	}, [])

	useEffect(() => {
		if (opened.current === docId) {
			return
		}

		const previous = opened.current

		opened.current = docId

		// Первый документ открывается в пустом состоянии: сбрасывать нечего.
		if (previous !== null) {
			resetAll()
		}
	}, [docId, resetAll])

	// Файлы могли изменить во внешнем редакторе: перечитываем модели без потери окна.
	useEffect(() => {
		if (!watchKey || !client.watch) {
			return
		}

		const paths = watchKey.split('\u0000')
		let stop: (() => void) | undefined
		let disposed = false

		async function refresh(changed: string[]) {
			const current = getData()

			if (!current) {
				return
			}

			const relevant = changed.filter(path => !ignoredPaths.has(pathKey(path)))

			if (relevant.length === 0) {
				return
			}

			const keys = new Set(relevant.map(pathKey))
			const open = [
				current.session,
				...current.related.map(item => item.session),
				...current.addons.map(item => item.session)
			]
			const dirty = open.filter(session => session.dirty && keys.has(pathKey(session.path)))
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
		}
	}, [client, getData, ignoredPaths, message, reloadPaths, watchKey])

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
		const current = getData()

		setExternal(null)

		if (!current || paths.length === 0) {
			return
		}

		void reloadPaths(current, paths).then(
			() => setExternalDirty(true),
			(reason: unknown) => message.error(toMessage(reason))
		)
	}

	return {
		external,
		externalDirty,
		resetExternal,
		resetAll,
		markExternalSaved,
		keepExternal,
		reloadExternal
	}
}
