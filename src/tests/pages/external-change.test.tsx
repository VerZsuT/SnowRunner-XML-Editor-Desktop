import type { DocumentClient } from '@/api/documents'
import type { SaveResult } from '@/api/bindings'
import { registerConfig } from '@/config'
import { EditorPage } from '@/pages/editor'
import type { ExternalChangeFile } from '@/pages/editor/components/external-change'
import { ExternalChangeDialog } from '@/pages/editor/components/external-change'
import { Lang, LOCALES } from '@/utilities/localization'
import { App as AntApp } from 'antd'
import { act, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

/** Поле модели документа. */
function field(
	name: string,
	selector: string,
	value: string | number | boolean | { x: number, y: number, z: number } | null,
	attrType = 'string'
) {
	return {
		value,
		defaultValue: null,
		descriptor: { name, selector, attrType, label: null, desc: null, limit: null, step: null, areas: null, options: null }
	}
}

/** Минимальный прицеп: редактор рисует отдельную таблицу. */
function trailer() {
	return {
		fileType: field('Type', '/Truck', 'Trailer'),
		truckData: {
			fuelCapacity: field('FuelCapacity', '/Truck/TruckData', 200, 'integer'),
			waterCapacity: field('WaterCapacity', '/Truck/TruckData', 0, 'integer'),
			repairsCapacity: field('RepairsCapacity', '/Truck/TruckData', 100, 'integer'),
			wheelRepairsCapacity: field('WheelRepairsCapacity', '/Truck/TruckData', 2, 'integer'),
			wheels: {
				wheels: [{
					suspensionHeight: field('SuspensionHeight', '/Truck/TruckData/Wheels/Wheel', 0.1, 'float'),
					suspensionStrength: field('SuspensionStrength', '/Truck/TruckData/Wheels/Wheel', 1, 'float')
				}]
			}
		},
		physicsModel: {
			body: {
				mass: field('Mass', '/Truck/PhysicsModel/Body', 1000, 'integer'),
				centerOfMassOffset: field('CenterOfMassOffset', '/Truck/PhysicsModel/Body', { x: 0, y: 0, z: 0 }, 'position'),
				body: null
			}
		},
		fuelMass: {
			body: {
				mass: field('Mass', '/Truck/FuelMass/Body', 100, 'integer'),
				centerOfMassOffset: null,
				body: null
			}
		},
		waterMass: null,
		gameData: {
			price: field('Price', '/Truck/GameData', 500, 'integer'),
			addonSlots: null,
			uiDesc: null,
			addonSockets: [],
			winchSockets: [],
			craneSockets: []
		}
	}
}

/** Изменённые файлы окна. */
const FILES: ExternalChangeFile[] = [
	{ name: 'scout_trailer_flatbed_1', path: 'scout_trailer_flatbed_1.xml' },
	{ name: 'engine_cummins', path: 'engine_cummins.xml' }
]

/** Клиент редактора с подпиской на watcher. */
function makeClient(dirty: boolean, path = 'scout_trailer_flatbed_1.xml') {
	let emit: ((paths: string[]) => void) | undefined
	const info = {
		docId: 'doc-1',
		kind: 'trailer' as const,
		name: 'scout_trailer_flatbed_1',
		path,
		archiveName: 'scout_trailer_flatbed_1.xml',
		dlc: null,
		modName: null,
		revision: 0,
		dirty
	}
	const base = {
		open: vi.fn(async () => info),
		openAt: vi.fn(),
		info: vi.fn(),
		list: vi.fn(async () => []),
		dirty: vi.fn(async () => []),
		close: vi.fn(async () => true),
		readTruck: vi.fn(async () => trailer()),
		readEngines: vi.fn(async () => []),
		readGearboxes: vi.fn(async () => []),
		readSuspensions: vi.fn(async () => []),
		readWinches: vi.fn(async () => []),
		readWheels: vi.fn(),
		readWheel: vi.fn(),
		readAddon: vi.fn(),
		readDefaults: vi.fn(async () => []),
		resetDefaults: vi.fn(),
		setAttr: vi.fn(),
		setText: vi.fn(),
		addElement: vi.fn(),
		removeElement: vi.fn(),
		moveElement: vi.fn(),
		save: vi.fn(),
		saveAll: vi.fn(async () => []),
		reset: vi.fn(async () => ({ ...info, revision: 1, dirty: false })),
		watch: vi.fn(async (_paths: string[], onChange: (paths: string[]) => void) => {
			emit = onChange

			return () => {
				emit = undefined
			}
		})
	}

	return {
		client: base as unknown as DocumentClient,
		emit(paths: string[]) {
			emit?.(paths)
		}
	}
}

/** Открывает редактор и ждёт подписку на watcher. */
async function openEditor(dirty: boolean, path?: string) {
	const handle = makeClient(dirty, path)

	render(
		<AntApp>
			<EditorPage name="scout_trailer_flatbed_1" kind="trailer" client={handle.client} onBack={() => {}} />
		</AntApp>
	)

	await screen.findByText('Полезное содержимое')
	await waitFor(() => expect(handle.client.watch).toHaveBeenCalled())

	return handle
}

describe('EditorPage: внешнее изменение', () => {
	beforeEach(() => {
		registerConfig()
	})

	it('спрашивает про dirty-документ и оставляет правки', async () => {
		const handle = await openEditor(true)

		act(() => handle.emit(['scout_trailer_flatbed_1.xml']))

		expect(await screen.findByText('Файл изменён вне редактора')).toBeInTheDocument()

		await userEvent.click(screen.getByRole('button', { name: 'Оставить моё' }))

		expect(handle.client.reset).not.toHaveBeenCalled()
		expect(screen.queryByText('Файл изменён вне редактора')).not.toBeInTheDocument()

		act(() => handle.emit(['scout_trailer_flatbed_1.xml']))

		await act(async () => {
			await Promise.resolve()
		})

		expect(screen.queryByText('Файл изменён вне редактора')).not.toBeInTheDocument()
	})

	it('перечитывает dirty-документ по выбору пользователя', async () => {
		const handle = await openEditor(true)

		act(() => handle.emit(['scout_trailer_flatbed_1.xml']))
		await screen.findByText('Файл изменён вне редактора')

		await userEvent.click(screen.getByRole('button', { name: 'Перечитать с диска' }))

		await waitFor(() => expect(handle.client.reset).toHaveBeenCalledWith('doc-1'))
		expect(screen.queryByText('Файл изменён вне редактора')).not.toBeInTheDocument()
		expect(handle.client.readTruck).toHaveBeenCalledTimes(2)
	})

	it('перечитывает чистый документ без окна', async () => {
		const handle = await openEditor(false)

		act(() => handle.emit(['scout_trailer_flatbed_1.xml']))

		await waitFor(() => expect(handle.client.reset).toHaveBeenCalledWith('doc-1'))
		expect(screen.queryByText('Файл изменён вне редактора')).not.toBeInTheDocument()
	})

	// Rust собирает путь документа из имени записи zip, поэтому после `[media]`
	// у него прямой слэш, а watcher присылает путь файловой системы — с обратными.
	it('перечитывает документ, если watcher прислал путь с обратными слэшами', async () => {
		const handle = await openEditor(false, 'C:\\data\\mainTemp\\[media]/classes\\trucks\\azov_5319.xml')

		act(() => handle.emit(['C:\\data\\mainTemp\\[media]\\classes\\trucks\\azov_5319.xml']))

		await waitFor(() => expect(handle.client.reset).toHaveBeenCalledWith('doc-1'))
		expect(handle.client.saveAll).not.toHaveBeenCalled()
	})

	it('разрешает сохранение после перечитывания по выбору пользователя', async () => {
		const handle = await openEditor(true)

		act(() => handle.emit(['scout_trailer_flatbed_1.xml']))
		await screen.findByText('Файл изменён вне редактора')

		await userEvent.click(screen.getByRole('button', { name: 'Перечитать с диска' }))

		await waitFor(() => expect(handle.client.reset).toHaveBeenCalledWith('doc-1'))
		await waitFor(() => expect(screen.getByRole('button', { name: 'save' })).toBeEnabled())
	})

	// Дальше файл не перечитывается сразу: сохранение ставит паузу watcher,
	// поэтому проверки ждут её окончания явным таймаутом.
	it('разрешает сохранение после перечитывания чистого документа', async () => {
		const handle = await openEditor(false)

		act(() => handle.emit(['scout_trailer_flatbed_1.xml']))

		await waitFor(() => expect(handle.client.reset).toHaveBeenCalledWith('doc-1'))

		const save = screen.getByRole('button', { name: 'save' })

		await waitFor(() => expect(save).toBeEnabled())

		await userEvent.click(save)

		// Правок в памяти нет, поэтому документы не пишутся: force пересобирает архив.
		await waitFor(() => expect(handle.client.saveAll).toHaveBeenCalledWith(true))
	})

	it('подхватывает внешнюю правку, пришедшую во время сохранения', async () => {
		const handle = await openEditor(false)

		act(() => handle.emit(['scout_trailer_flatbed_1.xml']))
		await waitFor(() => expect(handle.client.reset).toHaveBeenCalledTimes(1), { timeout: 5000 })

		let finish: ((value: SaveResult[]) => void) | undefined

		vi.mocked(handle.client.saveAll).mockImplementationOnce(() => new Promise(resolve => {
			finish = resolve
		}))

		await userEvent.click(screen.getByRole('button', { name: 'save' }))
		await waitFor(() => expect(handle.client.saveAll).toHaveBeenCalledWith(true))

		// Файл изменили ещё раз, пока шла запись: событие не должно потеряться.
		act(() => handle.emit(['scout_trailer_flatbed_1.xml']))
		await act(async () => finish?.([]))

		await waitFor(() => expect(handle.client.reset).toHaveBeenCalledTimes(2), { timeout: 5000 })
	})

	it('не перечитывает файл, записанный своим сохранением', async () => {
		const handle = await openEditor(false)

		act(() => handle.emit(['scout_trailer_flatbed_1.xml']))
		await waitFor(() => expect(handle.client.reset).toHaveBeenCalledTimes(1), { timeout: 5000 })

		let finish: ((value: SaveResult[]) => void) | undefined

		vi.mocked(handle.client.saveAll).mockImplementationOnce(() => new Promise(resolve => {
			finish = resolve
		}))

		await userEvent.click(screen.getByRole('button', { name: 'save' }))
		await waitFor(() => expect(handle.client.saveAll).toHaveBeenCalledWith(true))

		act(() => handle.emit(['scout_trailer_flatbed_1.xml']))
		await act(async () => finish?.([{
			docId: 'doc-1',
			path: 'scout_trailer_flatbed_1.xml',
			bytes: 10,
			revision: 7
		}]))

		// Отложенная проверка после паузы: событие своей записи документ не перечитывает.
		await act(async () => {
			await new Promise(resolve => setTimeout(resolve, 2_500))
		})

		expect(handle.client.reset).toHaveBeenCalledTimes(1)
		expect(screen.queryByText('Файл изменён вне редактора')).not.toBeInTheDocument()
	})
})

describe('ExternalChangeDialog', () => {
	const texts = LOCALES[Lang.ru].editor.externalChange

	it('показывает все изменённые файлы одним окном', () => {
		render(
			<AntApp>
				<ExternalChangeDialog
					open
					files={FILES}
					texts={texts}
					onReload={() => {}}
					onKeep={() => {}}
				/>
			</AntApp>
		)

		expect(screen.getByText(texts.title)).toBeInTheDocument()
		expect(screen.getByText(FILES[0].path)).toBeInTheDocument()
		expect(screen.getByText(FILES[1].path)).toBeInTheDocument()
	})

	it('вызывает выбранное действие один раз', async () => {
		const onReload = vi.fn()
		const onKeep = vi.fn()
		const user = userEvent.setup()

		render(
			<AntApp>
				<ExternalChangeDialog
					open
					files={FILES}
					texts={texts}
					onReload={onReload}
					onKeep={onKeep}
				/>
			</AntApp>
		)

		await user.click(screen.getByRole('button', { name: texts.reload }))

		expect(onReload).toHaveBeenCalledTimes(1)
		expect(onKeep).not.toHaveBeenCalled()
	})
})
