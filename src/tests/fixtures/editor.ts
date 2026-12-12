/**
 * Общие фабрики тестов редактора: модели документов, отчёты и клиент команд.
 *
 * Модели описывают только нужные сценарию поля: остальные остаются `null`,
 * поэтому объекты приводятся к типу через `as unknown as` — так же, как в
 * ответах Rust. Клиент по умолчанию отвечает пустыми данными, а конкретный
 * тест подменяет нужные методы через `overrides`.
 */

import type {
	ActionResetReport,
	AddonFile,
	DefaultsReport,
	DocumentInfo,
	DocumentKind,
	Field,
	GameTexts,
	Truck,
	TruckAddon
} from '@/api/bindings'
import type { DocumentClient } from '@/api/documents'
import { vi } from 'vitest'

/** Поле документа. */
export function field(
	name: string,
	selector: string,
	value: string | number | boolean | string[] | { x: number, y: number, z: number } | null,
	attrType = 'string',
	label: string | null = null,
	options: string[] | null = null
): Field<never> {
	return {
		value,
		defaultValue: null,
		descriptor: {
			name,
			selector,
			attrType,
			label,
			desc: null,
			limit: null,
			step: null,
			areas: null,
			options
		}
	} as Field<never>
}

/** Сведения об открытом документе. */
export function documentInfo(overrides: Partial<DocumentInfo> = {}): DocumentInfo {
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
export function addonDocumentInfo(path: string): DocumentInfo {
	const name = (path.split(/[\\/]/).pop() ?? 'addon').replace(/\.xml$/, '')

	return documentInfo({ docId: `doc-${name}`, kind: 'addon', name, path, archiveName: `${name}.xml` })
}

/** Отчёт о сбросе параметров к значениям игры. */
export function defaultsReport(overrides: Partial<DefaultsReport> = {}): DefaultsReport {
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
export function actionReport(overrides: Partial<ActionResetReport> = {}): ActionResetReport {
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

/** Отчёт импорта `.epf` с затронутыми документами. */
export function importReport(overrides: Record<string, unknown> = {}) {
	return {
		path: 'ank_mk38.epf',
		attributes: 2,
		actions: 1,
		skipped: 0,
		related: 1,
		addons: 0,
		missingRelated: 0,
		missingAddons: 0,
		shared: 0,
		overridden: 0,
		revision: 1,
		dirty: true,
		documents: [],
		...overrides
	}
}

/** Минимальный трак для отрисовки. */
export function truck(price = 1000): Truck {
	return {
		fileType: field('Type', '/Truck', 'Truck'),
		truckData: null,
		physicsModel: {
			body: {
				mass: field('Mass', '/Truck/PhysicsModel/Body', 6000, 'integer', 'physics.body.mass'),
				centerOfMassOffset: field(
					'CenterOfMassOffset',
					'/Truck/PhysicsModel/Body',
					{ x: -0.3, y: 0, z: 0 },
					'position',
					'physics.body.centerOfMassOffset'
				),
				body: null
			}
		},
		fuelMass: null,
		waterMass: null,
		gameData: {
			price: field('Price', '/Truck/GameData', price, 'integer', 'gameData.price'),
			unlockByExploration: field('UnlockByExploration', '/Truck/GameData', true, 'boolean'),
			unlockByRank: field('UnlockByRank', '/Truck/GameData', 5, 'integer'),
			country: field(
				'Country',
				'/Truck/GameData',
				['RU'],
				'stringArray',
				'truckGameData.country',
				['RU', 'US', 'CAS', 'NE', 'CE', 'WA']
			),
			winchSockets: [],
			craneSockets: [],
			addonSlots: null,
			addonSockets: [],
			uiDesc: null
		}
	} as unknown as Truck
}

/** Трак с двигателем в сокете: проверяет перечитывание связанных файлов. */
export function truckWithEngines(): Truck {
	return {
		...truck(),
		truckData: {
			fuelCapacity: field('FuelCapacity', '/Truck/TruckData', 100, 'integer'),
			waterCapacity: field('WaterCapacity', '/Truck/TruckData', 0, 'integer'),
			repairsCapacity: field('RepairsCapacity', '/Truck/TruckData', 0, 'integer'),
			wheelRepairsCapacity: field('WheelRepairsCapacity', '/Truck/TruckData', 0, 'integer'),
			backSteerSpeed: field('BackSteerSpeed', '/Truck/TruckData', null, 'float'),
			diffLockType: field('DiffLockType', '/Truck/TruckData', null, 'string'),
			engineStartDelay: field('EngineStartDelay', '/Truck/TruckData', null, 'float'),
			exhaustStartTime: field('ExhaustStartTime', '/Truck/TruckData', null, 'float'),
			responsiveness: field('Responsiveness', '/Truck/TruckData', null, 'float'),
			steerSpeed: field('SteerSpeed', '/Truck/TruckData', null, 'float'),
			truckImage: field('TruckImage', '/Truck/TruckData', null),
			truckType: field('TruckType', '/Truck/TruckData', null),
			winch: null,
			wheels: null,
			extraWheels: null,
			suspensionSocket: null,
			gearboxSocket: null,
			winchUpgradeSocket: null,
			fuelTank: null,
			engineSocket: {
				type: field('Type', '/Truck/TruckData/EngineSocket', 'engines_file'),
				default: field('Default', '/Truck/TruckData/EngineSocket', null)
			},
			compatibleWheels: []
		}
	} as unknown as Truck
}

/** Минимальный прицеп для отрисовки отдельной таблицы. */
export function trailer(): Truck {
	return {
		fileType: field('Type', '/Truck', 'Trailer'),
		truckData: {
			fuelCapacity: field('FuelCapacity', '/Truck/TruckData', 200, 'integer', 'truckData.fuelCapacity'),
			waterCapacity: field('WaterCapacity', '/Truck/TruckData', 0, 'integer', 'truckData.waterCapacity'),
			repairsCapacity: field('RepairsCapacity', '/Truck/TruckData', 100, 'integer', 'truckData.repairsCapacity'),
			wheelRepairsCapacity: field(
				'WheelRepairsCapacity',
				'/Truck/TruckData',
				2,
				'integer',
				'truckData.wheelRepairsCapacity'
			),
			wheels: {
				wheels: [{
					suspensionHeight: field(
						'SuspensionHeight',
						'/Truck/TruckData/Wheels/Wheel',
						0.1,
						'float',
						'truckWheel.suspensionHeight'
					),
					suspensionStrength: field(
						'SuspensionStrength',
						'/Truck/TruckData/Wheels/Wheel',
						1,
						'float',
						'truckWheel.suspensionStrength'
					)
				}]
			}
		},
		physicsModel: {
			body: {
				mass: field('Mass', '/Truck/PhysicsModel/Body', 1000, 'integer', 'physics.body.mass'),
				centerOfMassOffset: field(
					'CenterOfMassOffset',
					'/Truck/PhysicsModel/Body',
					{ x: 0, y: 0, z: 0 },
					'position',
					'physics.body.centerOfMassOffset'
				),
				body: null
			}
		},
		fuelMass: {
			body: {
				mass: field('Mass', '/Truck/FuelMass/Body', 100, 'integer', 'physics.body.mass'),
				centerOfMassOffset: null,
				body: null
			}
		},
		waterMass: null,
		gameData: {
			price: field('Price', '/Truck/GameData', 500, 'integer', 'gameData.price'),
			addonSlots: {
				quantity: field('Quantity', '/Truck/GameData/AddonSlots', 2, 'integer', 'addonSlots.quantity')
			},
			uiDesc: null,
			addonSockets: [],
			winchSockets: [],
			craneSockets: []
		}
	} as unknown as Truck
}

/** Файл аддона. */
export function addonFile(name: string): AddonFile {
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
export function addonModel(fuelCapacity: number): TruckAddon {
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

/** Клиент команд с подставными ответами: нужные методы подменяются через `overrides`. */
export function createDocumentClient(overrides: Partial<DocumentClient> = {}): DocumentClient {
	return {
		open: vi.fn(async (kind: DocumentKind) => (kind === 'engines'
			? documentInfo({
				docId: 'doc-engine',
				kind: 'engines',
				name: 'engines_file',
				path: 'engines_file.xml',
				archiveName: 'engines_file.xml'
			})
			: documentInfo())),
		openAt: vi.fn(async (path: string) => addonDocumentInfo(path)),
		info: vi.fn(async () => documentInfo()),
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
		setField: vi.fn(),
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
		reset: vi.fn(async () => documentInfo()),
		...overrides
	} as unknown as DocumentClient
}

/** Пустые игровые переводы: не обращаемся к ядру. */
export const gameTexts = async (): Promise<GameTexts> => ({ main: {}, mods: {} })

/** Состав данных `.epf` по умолчанию: все разделы включены. */
export const DEFAULT_SCOPE = { main: true, related: true, addons: true, actions: true }
