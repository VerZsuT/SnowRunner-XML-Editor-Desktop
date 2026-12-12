import type * as AddonsApi from '@/api/addons'
import type { AddonFile, AttrDescriptor, Field, FieldValue, GameTexts, Truck, TruckAddon } from '@/api/bindings'
import type { DocumentClient } from '@/api/documents'
import { registerConfig } from '@/config'
import { EditorPage } from '@/pages/editor'
import { App as AntApp } from 'antd'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

const mocks = vi.hoisted(() => ({ loadAddons: vi.fn() }))

vi.mock('@/api/addons', async importOriginal => {
	const actual = await importOriginal<typeof AddonsApi>()

	return { ...actual, loadAddons: mocks.loadAddons }
})

/** Поле документа. */
function field(
	name: string,
	selector: string,
	value: string | number | boolean | string[] | { x: number, y: number, z: number } | null,
	attrType = 'string'
): Field<never> {
	return {
		value,
		defaultValue: null,
		descriptor: {
			name,
			selector,
			attrType,
			label: null,
			desc: null,
			limit: null,
			step: null,
			areas: null,
			options: null
		}
	} as Field<never>
}

/** Трак с сокетами аддонов: по одному имени на секцию. */
function truck(names: string[]): Truck {
	return {
		fileType: field('Type', '/Truck', 'Truck'),
		truckData: null,
		physicsModel: null,
		fuelMass: null,
		waterMass: null,
		gameData: {
			price: field('Price', '/Truck/GameData', 1000, 'integer'),
			unlockByExploration: field('UnlockByExploration', '/Truck/GameData', true, 'boolean'),
			unlockByRank: field('UnlockByRank', '/Truck/GameData', 1, 'integer'),
			country: field('Country', '/Truck/GameData', ['RU']),
			excludeAddons: field('ExcludeAddons', '/Truck/GameData', []),
			winchSockets: [],
			craneSockets: [],
			addonSlots: null,
			addonSockets: names.map((name, index) => ({
				defaultAddon: field('DefaultAddon', `/Truck/GameData/AddonSockets[${index}]`, null),
				sockets: [{
					names: field('Names', `/Truck/GameData/AddonSockets[${index}]/Socket[0]`, [name], 'stringArray'),
					offset: field('Offset', `/Truck/GameData/AddonSockets[${index}]/Socket[0]`, null, 'position'),
					namesBlock: field('NamesBlock', `/Truck/GameData/AddonSockets[${index}]/Socket[0]`, [], 'stringArray'),
					addonShifts: []
				}]
			})),
			uiDesc: null
		}
	} as unknown as Truck
}

/** Сведения об открытом документе. */
function info() {
	return {
		docId: 'doc-1',
		kind: 'truck' as const,
		name: 'ank_mk38',
		path: 'ank_mk38.xml',
		archiveName: 'ank_mk38.xml',
		dlc: null,
		modName: null,
		revision: 0,
		dirty: false
	}
}

/** Результат мутации. */
function mutation(revision: number) {
	return { docId: 'doc-1', revision, selector: '/Truck/GameData', value: null, dirty: true }
}

/** Клиент команд с подставными ответами. */
function createClient(truckValue: Truck) {
	const setCrane = vi.fn(async () => mutation(1))
	const setTrailer = vi.fn(async () => mutation(1))
	const setBanditCrane = vi.fn(async () => mutation(1))
	const addElement = vi.fn(async () => mutation(1))
	const client = {
		open: vi.fn(async () => info()),
		openAt: vi.fn(async () => info()),
		info: vi.fn(async () => info()),
		list: vi.fn(async () => [info()]),
		dirty: vi.fn(async () => []),
		close: vi.fn(async () => true),
		readTruck: vi.fn(async () => truckValue),
		readEngines: vi.fn(async () => []),
		readGearboxes: vi.fn(async () => []),
		readSuspensions: vi.fn(async () => []),
		readWinches: vi.fn(async () => []),
		readWheels: vi.fn(),
		readWheel: vi.fn(),
		readAddon: vi.fn(),
		setField: vi.fn(async () => mutation(1)),
		addElement,
		removeElement: vi.fn(async () => mutation(1)),
		moveElement: vi.fn(async () => mutation(1)),
		setCrane,
		setTrailer,
		setBanditCrane,
		save: vi.fn(),
		saveAll: vi.fn(async () => []),
		reset: vi.fn(async () => info())
	} as unknown as DocumentClient

	return { client, setCrane, setTrailer, addElement }
}

/** Файл аддона. */
function addonFile(name: string): AddonFile {
	return {
		name,
		path: `D:\\data\\${name}.xml`,
		archiveName: `[media]\\classes\\trucks\\addons\\${name}.xml`,
		uiName: null,
		installType: 'FrameAddon',
		tuning: false,
		installed: true,
		dlc: null,
		modName: null
	}
}

/** Сведения об открытом аддоне. */
function addonInfo(name: string) {
	return {
		docId: `doc-${name}`,
		kind: 'addon' as const,
		name,
		path: `D:\\data\\${name}.xml`,
		archiveName: `[media]\\classes\\trucks\\addons\\${name}.xml`,
		dlc: null,
		modName: null,
		revision: 0,
		dirty: false
	}
}

/** Модель аддона без TruckData. */
function addonWithoutTruckData(): TruckAddon {
	return { truckData: null, gameData: null }
}

/** Модель аддона с запасами. */
function addonModel(fuelCapacity: number): TruckAddon {
	const selector = '/TruckAddon/TruckData'

	return {
		truckData: {
			fuelCapacity: field('FuelCapacity', selector, fuelCapacity, 'integer'),
			waterCapacity: field('WaterCapacity', selector, 0, 'integer'),
			repairsCapacity: field('RepairsCapacity', selector, 0, 'integer'),
			wheelRepairsCapacity: field('WheelRepairsCapacity', selector, 0, 'integer')
		} as TruckAddon['truckData'],
		gameData: null
	}
}

/** Клиент двух аддонов с изменяемыми запасами. */
function addonValuesClient(initial: Record<string, number>) {
	const base = createClient(truck([]))
	const values = new Map(Object.entries(initial))
	const setField = vi.fn(async (
		docId: string,
		revision: number,
		descriptor: AttrDescriptor,
		value: FieldValue
	) => {
		if (descriptor.name === 'FuelCapacity' && value.kind === 'number' && value.value !== null) {
			values.set(docId.slice('doc-'.length), value.value)
		}

		return { docId, revision: revision + 1, selector: descriptor.selector, value: null, dirty: true }
	})
	const readAddon = vi.fn(async (docId: string) => addonModel(values.get(docId.slice('doc-'.length)) ?? 0))
	const client = {
		...base.client,
		openAt: vi.fn(async (path: string) => addonInfo(path.includes('a.xml') ? 'a' : 'b')),
		readAddon,
		setField
	} as unknown as DocumentClient

	return { client, setField }
}

/** Клиент аддона без TruckData: блок создаётся при первой записи. */
function addonDraftClient() {
	const base = createClient(truck([]))
	let created = false
	const addElement = vi.fn(async () => {
		created = true

		return mutation(1)
	})
	const readAddon = vi.fn(async () => (created ? addonModel(0) : addonWithoutTruckData()))
	const setField = vi.fn(async (
		docId: string,
		revision: number,
		descriptor: AttrDescriptor,
		value: FieldValue
	) => ({ docId, revision: revision + 1, selector: descriptor.selector, value: null, dirty: true }))
	const client = {
		...base.client,
		openAt: vi.fn(async () => addonInfo('draft')),
		readAddon,
		addElement,
		setField
	} as unknown as DocumentClient

	return { client, addElement, setField }
}

/** Пустые переводы. */
const texts = async (): Promise<GameTexts> => ({ main: {}, mods: {} })

describe('действия с аддонами трака', () => {
	beforeEach(() => {
		registerConfig()
		mocks.loadAddons.mockReset()
	})

	it('добавляет кран US через команду', async () => {
		const { client, setCrane } = createClient(truck(['MinicraneRU']))

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={client} texts={texts} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		fireEvent.click(screen.getByRole('button', { name: 'Дополнительно' }))
		expect(await screen.findByText('Краны')).toBeInTheDocument()
		fireEvent.click(screen.getByRole('button', { name: 'Краны' }))
		fireEvent.click(screen.getByRole('button', { name: 'Добавить' }))

		await waitFor(() => expect(setCrane).toHaveBeenCalledWith('doc-1', 0, 'us', true))
	})

	it('добавляет прицеп скаута', async () => {
		const { client, setTrailer } = createClient(truck(['Trailer']))

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={client} texts={texts} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		fireEvent.click(screen.getByRole('button', { name: 'Дополнительно' }))
		expect(await screen.findByText('Прицепы')).toBeInTheDocument()
		fireEvent.click(screen.getByRole('button', { name: 'Прицепы' }))
		fireEvent.click(screen.getByRole('button', { name: 'Добавить' }))

		await waitFor(() => expect(setTrailer).toHaveBeenCalledWith('doc-1', 0, 'scout', true))
	})
})

describe('содержимое аддонов', () => {
	beforeEach(() => {
		registerConfig()
		mocks.loadAddons.mockReset()
	})

	it('показывает значение аддона A после переключения A → B → A', async () => {
		const { client, setField } = addonValuesClient({ a: 10, b: 30 })

		mocks.loadAddons.mockResolvedValue([addonFile('a'), addonFile('b')])

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={client} texts={texts} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		fireEvent.click(screen.getByRole('button', { name: 'Дополнительно' }))
		fireEvent.click(screen.getByRole('button', { name: 'Содержимое аддонов' }))
		fireEvent.click(await screen.findByRole('button', { name: 'Загрузить аддоны' }))

		const fuelA = await screen.findByDisplayValue('10')

		fireEvent.change(fuelA, { target: { value: '20' } })
		fireEvent.blur(fuelA)

		await waitFor(() => expect(setField).toHaveBeenCalledWith(
			'doc-a',
			expect.any(Number),
			expect.objectContaining({ name: 'FuelCapacity' }),
			{ kind: 'number', value: 20 }
		))

		expect(await screen.findByDisplayValue('20')).toBeInTheDocument()

		await userEvent.click(screen.getByRole('combobox'))
		await userEvent.click(await screen.findByTitle('b'))

		expect(await screen.findByDisplayValue('30')).toBeInTheDocument()

		await userEvent.click(screen.getByRole('combobox'))
		await userEvent.click(await screen.findByTitle('a'))

		expect(await screen.findByDisplayValue('20')).toBeInTheDocument()
	})

	it('не создаёт TruckData от клика и потери фокуса без ввода', async () => {
		const { client, addElement } = addonDraftClient()

		mocks.loadAddons.mockResolvedValue([addonFile('draft')])

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={client} texts={texts} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		fireEvent.click(screen.getByRole('button', { name: 'Дополнительно' }))
		fireEvent.click(screen.getByRole('button', { name: 'Содержимое аддонов' }))
		fireEvent.click(await screen.findByRole('button', { name: 'Загрузить аддоны' }))

		const input = (await screen.findAllByPlaceholderText('0'))[0]

		fireEvent.click(input)
		fireEvent.blur(input)

		expect(addElement).not.toHaveBeenCalled()
		expect(screen.queryByLabelText('unsaved')).not.toBeInTheDocument()
	})

	it('создаёт TruckData один раз и пишет только введённое поле', async () => {
		const { client, addElement, setField } = addonDraftClient()

		mocks.loadAddons.mockResolvedValue([addonFile('draft')])

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={client} texts={texts} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		fireEvent.click(screen.getByRole('button', { name: 'Дополнительно' }))
		fireEvent.click(screen.getByRole('button', { name: 'Содержимое аддонов' }))
		fireEvent.click(await screen.findByRole('button', { name: 'Загрузить аддоны' }))

		const input = (await screen.findAllByPlaceholderText('0'))[0]

		fireEvent.change(input, { target: { value: '5' } })
		fireEvent.blur(input)

		await waitFor(() => expect(addElement).toHaveBeenCalledTimes(1))
		await waitFor(() => expect(setField).toHaveBeenCalledTimes(1))

		expect(addElement).toHaveBeenCalledWith('doc-draft', 0, '/TruckAddon', 'TruckData', null)
		expect(setField).toHaveBeenCalledWith(
			'doc-draft',
			1,
			expect.objectContaining({ name: 'WheelRepairsCapacity' }),
			{ kind: 'number', value: 5 }
		)
	})
})
