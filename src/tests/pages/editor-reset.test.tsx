import type * as AddonsApi from '@/api/addons'
import type {
	ActionResetReport,
	AddonFile,
	DefaultsReport,
	DocumentInfo,
	DocumentKind,
	Field,
	GameTexts,
	SaveResult,
	Truck,
	TruckAddon
} from '@/api/bindings'
import type { DocumentClient } from '@/api/documents'
import { registerConfig } from '@/config'
import { EditorPage } from '@/pages/editor'
import { App as AntApp } from 'antd'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

const mocks = vi.hoisted(() => ({
	loadAddons: vi.fn(),
	unmarkEdited: vi.fn()
}))

vi.mock('@/api/addons', async importOriginal => {
	const actual = await importOriginal<typeof AddonsApi>()

	return { ...actual, loadAddons: mocks.loadAddons }
})

vi.mock('@/api/lists', () => ({ unmarkEdited: mocks.unmarkEdited }))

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

/** Модель трака; имена задают действия в сокетах аддонов. */
function truck(actions: string[] = []): Truck {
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
			winchSockets: [],
			craneSockets: [],
			addonSlots: null,
			addonSockets: actions.map((name, index) => ({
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

/** Трак с двигателем в сокете: даёт открытый связанный документ. */
function truckWithEngines(): Truck {
	return {
		...truck(),
		truckData: {
			fuelCapacity: field('FuelCapacity', '/Truck/TruckData', 100, 'integer'),
			waterCapacity: field('WaterCapacity', '/Truck/TruckData', 0, 'integer'),
			repairsCapacity: field('RepairsCapacity', '/Truck/TruckData', 0, 'integer'),
			wheelRepairsCapacity: field('WheelRepairsCapacity', '/Truck/TruckData', 0, 'integer'),
			winch: null,
			wheels: null,
			extraWheels: null,
			suspensionSocket: null,
			gearboxSocket: null,
			winchUpgradeSocket: null,
			fuelTank: null,
			compatibleWheels: [],
			engineSocket: {
				type: field('Type', '/Truck/TruckData/EngineSocket', 'engines_file'),
				default: field('Default', '/Truck/TruckData/EngineSocket', null)
			}
		}
	} as unknown as Truck
}

/** Минимальный прицеп для отдельной таблицы. */
function trailer(): Truck {
	return {
		fileType: field('Type', '/Truck', 'Trailer'),
		truckData: {
			fuelCapacity: field('FuelCapacity', '/Truck/TruckData', 200, 'integer'),
			waterCapacity: field('WaterCapacity', '/Truck/TruckData', 0, 'integer'),
			repairsCapacity: field('RepairsCapacity', '/Truck/TruckData', 100, 'integer'),
			wheelRepairsCapacity: field('WheelRepairsCapacity', '/Truck/TruckData', 2, 'integer'),
			wheels: null
		},
		physicsModel: null,
		fuelMass: null,
		waterMass: null,
		gameData: {
			price: field('Price', '/Truck/GameData', 500, 'integer'),
			unlockByExploration: null,
			unlockByRank: null,
			country: null,
			addonSlots: { quantity: field('Quantity', '/Truck/GameData/AddonSlots', 2, 'integer') },
			addonSockets: [],
			winchSockets: [],
			craneSockets: [],
			uiDesc: null
		}
	} as unknown as Truck
}

/** Сведения об открытом документе. */
function info(overrides: Partial<DocumentInfo> = {}): DocumentInfo {
	return {
		docId: 'doc-1',
		kind: 'truck',
		name: 'ank_mk38',
		path: 'ank_mk38.xml',
		archiveName: 'ank_mk38.xml',
		dlc: null,
		modName: null,
		revision: 0,
		dirty: false,
		...overrides
	}
}

/** Сведения об открытом аддоне по пути. */
function addonInfo(path: string): DocumentInfo {
	const name = (path.split(/[\\/]/).pop() ?? 'addon').replace(/\.xml$/, '')

	return info({ docId: `doc-${name}`, kind: 'addon', name, path, archiveName: `${name}.xml` })
}

/** Отчёт о сбросе параметров к значениям игры. */
function defaultsReport(overrides: Partial<DefaultsReport> = {}): DefaultsReport {
	return {
		docId: 'doc-1',
		revision: 1,
		dirty: true,
		changed: 2,
		total: 5,
		authoritative: true,
		...overrides
	}
}

/** Отчёт о сбросе действий к снимку. */
function actionReport(overrides: Partial<ActionResetReport> = {}): ActionResetReport {
	return {
		docId: 'doc-1',
		revision: 1,
		dirty: true,
		changed: 0,
		skipped: [],
		hasBaseline: true,
		...overrides
	}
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

/** Клиент команд с подставными ответами. */
function createClient(overrides: Partial<DocumentClient> = {}): DocumentClient {
	return {
		open: vi.fn(async (kind: DocumentKind) => (kind === 'engines'
			? info({
				docId: 'doc-engine',
				kind: 'engines',
				name: 'engines_file',
				path: 'engines_file.xml',
				archiveName: 'engines_file.xml'
			})
			: info())),
		openAt: vi.fn(async (path: string) => addonInfo(path)),
		info: vi.fn(async () => info()),
		list: vi.fn(async () => []),
		dirty: vi.fn(async () => []),
		close: vi.fn(async () => true),
		readTruck: vi.fn(async () => truck()),
		readEngines: vi.fn(async () => []),
		readGearboxes: vi.fn(async () => []),
		readSuspensions: vi.fn(async () => []),
		readWinches: vi.fn(async () => []),
		readWheels: vi.fn(async () => { throw new Error('не используется') }),
		readWheel: vi.fn(async () => { throw new Error('не используется') }),
		readAddon: vi.fn(async () => addonModel(0)),
		setAttr: vi.fn(),
		setText: vi.fn(),
		addElement: vi.fn(),
		removeElement: vi.fn(),
		moveElement: vi.fn(),
		setCrane: vi.fn(),
		setTrailer: vi.fn(),
		setBanditCrane: vi.fn(),
		resetActions: vi.fn(async () => actionReport()),
		save: vi.fn(),
		saveAll: vi.fn(async () => []),
		readDefaults: vi.fn(async () => []),
		resetDefaults: vi.fn(async (docId: string) => defaultsReport({ docId })),
		reset: vi.fn(async () => info()),
		...overrides
	} as unknown as DocumentClient
}

/** Пустые игровые переводы: не обращаемся к ядру. */
const gameTexts = async (): Promise<GameTexts> => ({ main: {}, mods: {} })

/** Открывает диалог сброса из меню редактора. */
async function openResetDialog() {
	await screen.findByText('Разблокировка')
	await userEvent.click(screen.getByLabelText('editor-menu'))
	await userEvent.click(await screen.findByText('Сбросить'))

	return screen.findByRole('dialog')
}

/** Подтверждает сброс кнопкой диалога. */
async function confirmReset(dialog?: HTMLElement) {
	const target = dialog ?? await screen.findByRole('dialog')

	await userEvent.click(target.querySelector('.ant-btn-primary') as HTMLElement)
}

/** Открывает группу «Содержимое аддонов» и загружает список. */
async function loadAddonGroup() {
	fireEvent.click(await screen.findByRole('button', { name: 'Дополнительно' }))
	fireEvent.click(await screen.findByRole('button', { name: 'Содержимое аддонов' }))
	fireEvent.click(await screen.findByRole('button', { name: 'Загрузить аддоны' }))
}

describe('области сброса', () => {
	beforeEach(() => {
		registerConfig()
		mocks.loadAddons.mockReset()
		mocks.loadAddons.mockResolvedValue([])
		mocks.unmarkEdited.mockReset()
		mocks.unmarkEdited.mockResolvedValue(true)
	})

	it('показывает все доступные области сброса', async () => {
		const client = createClient({ readTruck: vi.fn(async () => truckWithEngines()) })

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={client} texts={gameTexts} onBack={() => {}} />
			</AntApp>
		)

		await openResetDialog()

		expect(screen.getByText('Сброс параметров')).toBeInTheDocument()
		expect(screen.getByRole('checkbox', { name: 'Основной файл' })).toBeChecked()
		expect(screen.getByRole('checkbox', { name: /Двигатели, коробки/ })).toBeChecked()
		expect(screen.getByRole('checkbox', { name: 'Аддоны' })).toBeChecked()
		expect(screen.getByRole('checkbox', { name: /Краны, прицепы/ })).toBeChecked()
		expect(screen.getByRole('checkbox', { name: /Двигатели, коробки/ })).toBeEnabled()
		expect(screen.getByRole('checkbox', { name: /Краны, прицепы/ })).toBeEnabled()
		expect(screen.getByText('Метка «изменён» снимается при полном сбросе')).toBeInTheDocument()
		expect(screen.getByText('Все устанавливаемые аддоны трака, включая неоткрытые')).toBeInTheDocument()
	})

	it('выключает недоступные области у прицепа', async () => {
		const client = createClient({ readTruck: vi.fn(async () => trailer()) })

		render(
			<AntApp>
				<EditorPage
					name="scout_trailer_flatbed_1"
					kind="trailer"
					client={client}
					texts={gameTexts}
					onBack={() => {}}
				/>
			</AntApp>
		)

		await screen.findByText('Полезное содержимое')
		await userEvent.click(screen.getByLabelText('editor-menu'))
		await userEvent.click(await screen.findByText('Сбросить'))

		expect(await screen.findByRole('checkbox', { name: /Двигатели, коробки/ })).toBeDisabled()
		expect(screen.getByRole('checkbox', { name: /Краны, прицепы/ })).toBeDisabled()
	})

	it('не вызывает методы отключённых областей', async () => {
		const resetDefaults = vi.fn(async (docId: string) => defaultsReport({ docId }))
		const resetActions = vi.fn(async () => actionReport())
		const openAt = vi.fn(async (path: string) => addonInfo(path))
		const client = createClient({
			readTruck: vi.fn(async () => truckWithEngines()),
			resetDefaults,
			resetActions,
			openAt
		})

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={client} texts={gameTexts} onBack={() => {}} />
			</AntApp>
		)

		const dialog = await openResetDialog()

		await userEvent.click(screen.getByRole('checkbox', { name: /Двигатели, коробки/ }))
		await userEvent.click(screen.getByRole('checkbox', { name: 'Аддоны' }))
		await userEvent.click(screen.getByRole('checkbox', { name: /Краны, прицепы/ }))
		await confirmReset(dialog)

		await waitFor(() => expect(resetDefaults).toHaveBeenCalled())

		expect(resetDefaults).toHaveBeenCalledTimes(1)
		expect(resetDefaults).toHaveBeenCalledWith('doc-1')
		expect(resetActions).not.toHaveBeenCalled()
		expect(openAt).not.toHaveBeenCalled()
		expect(mocks.loadAddons).not.toHaveBeenCalled()
	})

	it('вызывает resetActions только для трака и при выбранных действиях', async () => {
		const resetActions = vi.fn(async () => actionReport({ changed: 2 }))
		const client = createClient({
			readTruck: vi.fn(async () => truck(['MinicraneRU'])),
			resetActions
		})

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={client} texts={gameTexts} onBack={() => {}} />
			</AntApp>
		)

		const dialog = await openResetDialog()

		await confirmReset(dialog)

		await waitFor(() => expect(resetActions).toHaveBeenCalledWith('doc-1'))
		expect(await screen.findByText('Возвращено действий: 2')).toBeInTheDocument()
	})

	it('не вызывает resetActions без выбранной области', async () => {
		const resetActions = vi.fn(async () => actionReport())
		const client = createClient({
			readTruck: vi.fn(async () => truck(['MinicraneRU'])),
			resetActions
		})

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={client} texts={gameTexts} onBack={() => {}} />
			</AntApp>
		)

		const dialog = await openResetDialog()

		await userEvent.click(screen.getByRole('checkbox', { name: /Краны, прицепы/ }))
		await confirmReset(dialog)

		expect(await screen.findByText('Сброшено полей: 2. Не забудьте сохранить изменения')).toBeInTheDocument()
		expect(resetActions).not.toHaveBeenCalled()
	})

	it('не вызывает resetActions у прицепа', async () => {
		const resetActions = vi.fn(async () => actionReport())
		const client = createClient({
			readTruck: vi.fn(async () => trailer()),
			resetActions
		})

		render(
			<AntApp>
				<EditorPage
					name="scout_trailer_flatbed_1"
					kind="trailer"
					client={client}
					texts={gameTexts}
					onBack={() => {}}
				/>
			</AntApp>
		)

		await screen.findByText('Полезное содержимое')
		await userEvent.click(screen.getByLabelText('editor-menu'))
		await userEvent.click(await screen.findByText('Сбросить'))

		const dialog = await screen.findByRole('dialog')

		await confirmReset(dialog)

		expect(await screen.findByText('Сброшено полей: 2. Не забудьте сохранить изменения')).toBeInTheDocument()
		expect(resetActions).not.toHaveBeenCalled()
	})

	it('перечитывает модели и сообщает суммы полей и действий', async () => {
		const resetDefaults = vi.fn(async (docId: string) => (docId === 'doc-engine'
			? defaultsReport({ docId, changed: 1, total: 4 })
			: defaultsReport({ docId, changed: 2, total: 5 })))
		const resetActions = vi.fn(async () => actionReport({ changed: 3 }))
		const readTruck = vi.fn(async () => truckWithEngines())
		const readEngines = vi.fn(async () => [])
		const client = createClient({ readTruck, readEngines, resetDefaults, resetActions })

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={client} texts={gameTexts} onBack={() => {}} />
			</AntApp>
		)

		const dialog = await openResetDialog()

		await confirmReset(dialog)

		expect(await screen.findByText('Сброшено полей: 3. Не забудьте сохранить изменения')).toBeInTheDocument()
		expect(await screen.findByText('Возвращено действий: 3')).toBeInTheDocument()
		expect(readTruck).toHaveBeenCalledTimes(2)
		expect(readEngines).toHaveBeenCalledTimes(2)
	})
})

describe('все аддоны трака', () => {
	beforeEach(() => {
		registerConfig()
		mocks.loadAddons.mockReset()
		mocks.loadAddons.mockResolvedValue([addonFile('a'), addonFile('b')])
		mocks.unmarkEdited.mockReset()
		mocks.unmarkEdited.mockResolvedValue(true)
	})

	/** Клиент двух аддонов с разными запасами. */
	function addonsClient(overrides: Partial<DocumentClient> = {}) {
		const readAddon = vi.fn(async (docId: string) => addonModel(docId === 'doc-b' ? 30 : 10))
		const resetDefaults = vi.fn(async (docId: string) => defaultsReport({ docId }))
		const client = createClient({ readAddon, resetDefaults, ...overrides })

		return { client, readAddon, resetDefaults }
	}

	it('открывает и сбрасывает открытый и ещё не открытый аддоны', async () => {
		const { client, readAddon, resetDefaults } = addonsClient()

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={client} texts={gameTexts} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		await loadAddonGroup()

		expect(await screen.findByDisplayValue('10')).toBeInTheDocument()

		const dialog = await openResetDialog()

		await confirmReset(dialog)
		await waitFor(() => expect(resetDefaults).toHaveBeenCalledWith('doc-b'))

		expect(resetDefaults).toHaveBeenCalledWith('doc-a')
		expect(client.openAt).toHaveBeenCalledTimes(2)
		expect(readAddon).not.toHaveBeenCalledWith('doc-b')
		expect(await screen.findByDisplayValue('10')).toBeInTheDocument()
	})

	it('закрывает скрытую сессию после сохранения', async () => {
		const saveAll = vi.fn(async (): Promise<SaveResult[]> => [])
		const { client } = addonsClient({ saveAll })

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={client} texts={gameTexts} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		await loadAddonGroup()
		await screen.findByDisplayValue('10')

		const dialog = await openResetDialog()

		await confirmReset(dialog)
		await waitFor(() => expect(client.openAt).toHaveBeenCalledTimes(2))

		await userEvent.click(screen.getByRole('button', { name: 'save' }))

		await waitFor(() => expect(saveAll).toHaveBeenCalled())
		expect(client.close).toHaveBeenCalledWith('doc-b', true)
	})

	it('закрывает скрытую сессию при отказе от сохранения и не пишет файлы', async () => {
		const saveAll = vi.fn(async (): Promise<SaveResult[]> => [])
		const { client } = addonsClient({ saveAll })

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={client} texts={gameTexts} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		await loadAddonGroup()
		await screen.findByDisplayValue('10')

		const dialog = await openResetDialog()

		await confirmReset(dialog)
		await waitFor(() => expect(client.openAt).toHaveBeenCalledTimes(2))

		await userEvent.click(screen.getByLabelText('back'))

		await userEvent.click(await screen.findByRole('button', { name: 'Закрыть' }))

		await waitFor(() => expect(client.close).toHaveBeenCalledWith('doc-b', true))
		expect(saveAll).not.toHaveBeenCalled()
	})

	it('переиспользует скрытую сессию при открытии аддона', async () => {
		const { client, readAddon } = addonsClient()

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={client} texts={gameTexts} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		await loadAddonGroup()
		await screen.findByDisplayValue('10')

		const dialog = await openResetDialog()

		await confirmReset(dialog)
		await waitFor(() => expect(client.openAt).toHaveBeenCalledTimes(2))

		await userEvent.click(screen.getByRole('combobox'))
		await userEvent.click(await screen.findByTitle('b'))

		await waitFor(() => expect(readAddon).toHaveBeenCalledWith('doc-b'))
		expect(client.openAt).toHaveBeenCalledTimes(2)
		expect(await screen.findByDisplayValue('30')).toBeInTheDocument()
	})

	it('ошибка открытия одного аддона не отменяет остальные', async () => {
		const openAt = vi.fn(async (path: string) => {
			if (path.includes('b.xml')) {
				throw new Error('аддон недоступен')
			}

			return addonInfo(path)
		})
		const { client, resetDefaults } = addonsClient({ openAt })

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={client} texts={gameTexts} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		await loadAddonGroup()
		await screen.findByDisplayValue('10')

		const dialog = await openResetDialog()

		await confirmReset(dialog)

		expect(await screen.findByText('аддон недоступен')).toBeInTheDocument()
		expect(resetDefaults).toHaveBeenCalledWith('doc-a')
	})
})
