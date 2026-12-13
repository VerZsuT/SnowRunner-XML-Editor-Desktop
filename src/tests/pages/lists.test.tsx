import type { ActionResetReport, DefaultsReport, EpfScope, GameTexts, Truck, VehicleFile } from '@/api/bindings'
import type { DocumentClient } from '@/api/documents'
import { ArchiveGuardProvider } from '@/components/archive-guard'
import { CommandFailure } from '@/api/invoke'
import type * as AddonsApi from '@/api/addons'
import * as ModsApi from '@/api/mods'
import { registerConfig } from '@/config'
import { ListsPage } from '@/pages/lists'
import type { ResetSummary, VehicleActions, VehicleTarget } from '@/pages/lists/actions'
import { createVehicleActions } from '@/pages/lists/actions'
import type { EpfTransferClient } from '@/api/epf'
import type { ModsClient } from '@/pages/lists/components/mods-modal'
import type { ListMode } from '@/pages/lists/components/vehicle-item'
import { VehicleItem } from '@/pages/lists/components/vehicle-item'
import { invalidateModPreviews } from '@/pages/lists/mod-preview'
import {
	filterVehicles,
	searchSegments,
	sortVehicles,
	vehicleName,
	vehicleSource
} from '@/pages/lists/utilities'
import { Lang, LOCALES } from '@/utilities/localization'
import { open, save } from '@tauri-apps/plugin-dialog'
import { App as AntApp } from 'antd'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

/** Состав данных `.epf` по умолчанию: все разделы включены. */
const DEFAULT_SCOPE: EpfScope = { main: true, related: true, addons: true, actions: true }

const addonsMocks = vi.hoisted(() => ({ loadAddons: vi.fn() }))

vi.mock('@/api/addons', async importOriginal => {
	const actual = await importOriginal<typeof AddonsApi>()

	return { ...actual, loadAddons: addonsMocks.loadAddons }
})

vi.mock('@tauri-apps/plugin-dialog', () => ({
	open: vi.fn(),
	save: vi.fn()
}))

vi.mock('@/api/mods', async importOriginal => {
	const actual = await importOriginal<typeof ModsApi>()

	return { ...actual, modPreview: vi.fn() }
})

/** Файл автомобиля. */
function file(
	name: string,
	options: {
		dlc?: string
		modName?: string
		truckType?: string
		uiName?: string
		uiIcon?: string
	} = {}
): VehicleFile {
	return {
		name,
		path: `${name}.xml`,
		archiveName: `[media]\\classes\\trucks\\${name}.xml`,
		truckType: options.truckType ?? null,
		dlc: options.dlc ?? null,
		modName: options.modName ?? null,
		uiName: options.uiName ?? null,
		uiIcon: options.uiIcon ?? null
	}
}

/** Итог сброса файла из списка. */
function report(overrides: Partial<ResetSummary> = {}): ResetSummary {
	return {
		changed: 2,
		canUnmark: true,
		hasDefaults: true,
		actionsChanged: 0,
		actionsSkipped: 0,
		...overrides
	}
}

/** Отчёт сброса полей одного документа. */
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

/** Отчёт сброса действий трака. */
function actionReport(overrides: Partial<ActionResetReport> = {}): ActionResetReport {
	return {
		docId: 'doc-1',
		revision: 1,
		dirty: true,
		changed: 1,
		skipped: [],
		hasBaseline: true,
		...overrides
	}
}

/** Трак без сокетов и связанных документов. */
function truckModel(): Truck {
	return {
		fileType: null,
		truckData: null,
		gameData: null,
		physicsModel: null,
		fuelMass: null,
		waterMass: null
	} as unknown as Truck
}

/** Сведения об открытом документе. */
function info(kind: 'truck' | 'addon' = 'truck') {
	return {
		docId: kind === 'truck' ? 'doc-1' : 'doc-addon',
		kind,
		name: kind === 'truck' ? 'ank_mk38' : 'addon',
		path: kind === 'truck' ? 'ank_mk38.xml' : 'addon.xml',
		archiveName: kind === 'truck'
			? '[media]\\classes\\trucks\\ank_mk38.xml'
			: '[media]\\classes\\trucks\\addons\\addon.xml',
		dlc: null,
		modName: null,
		revision: 0,
		dirty: false
	}
}

/** Действия контекстного меню с подставными ответами. */
function actions(overrides: Partial<VehicleActions> = {}): VehicleActions {
	return {
		export: vi.fn(async () => 3),
		import: vi.fn(async () => 2),
		reset: vi.fn(async () => report()),
		...overrides
	}
}

/** Клиент документов с подставными ответами для действий списка. */
function client(overrides: Partial<DocumentClient> = {}): DocumentClient {
	return {
		open: vi.fn(async () => info()),
		openAt: vi.fn(async () => info('addon')),
		readTruck: vi.fn(async () => truckModel()),
		readEngines: vi.fn(async () => []),
		readGearboxes: vi.fn(async () => []),
		readSuspensions: vi.fn(async () => []),
		readWinches: vi.fn(async () => []),
		readWheels: vi.fn(async () => ({ tires: [], rims: [] })),
		readAddon: vi.fn(async () => ({ truckData: null, gameData: null })),
		resetActions: vi.fn(async () => actionReport()),
		resetDefaults: vi.fn(async () => defaultsReport()),
		save: vi.fn(async () => ({ docId: 'doc-1', path: 'ank_mk38.xml', bytes: 10, revision: 1 })),
		saveAll: vi.fn(async () => []),
		close: vi.fn(async () => true),
		exportEpf: vi.fn(async () => ({
			path: 'ank_mk38.epf',
			selectors: 1,
			attributes: 3,
			actions: 0,
			related: 0,
			addons: 0,
			missingRelated: 0,
			missingAddons: 0
		})),
		importEpf: vi.fn(async () => ({
			path: 'ank_mk38.epf',
			attributes: 2,
			actions: 0,
			skipped: 0,
			related: 0,
			addons: 0,
			missingRelated: 0,
			missingAddons: 0,
			shared: 0,
			overridden: 0,
			revision: 1,
			dirty: false,
			documents: []
		})),
		...overrides
	} as unknown as DocumentClient
}

/** Клиент массового обмена `.epf` с подставными ответами. */
function transferClient(overrides: Partial<EpfTransferClient> = {}): EpfTransferClient {
	return {
		scan: vi.fn(async () => ({ files: [] })),
		importMany: vi.fn(async () => ({
			imported: 1,
			unchanged: 0,
			attributes: 4,
			actions: 0,
			skipped: 0,
			related: 0,
			addons: 0,
			missingRelated: 0,
			missingAddons: 0,
			shared: 0,
			overridden: 0,
			cancelled: false,
			backup: null,
			errors: []
		})),
		exportMany: vi.fn(async () => ({
			path: 'SnowRunner.epf',
			exported: 1,
			selectors: 1,
			attributes: 3,
			actions: 0,
			related: 0,
			addons: 0,
			missingRelated: 0,
			missingAddons: 0,
			cancelled: false,
			errors: []
		})),
		...overrides
	}
}

describe('ListsPage', () => {
	beforeEach(() => {
		registerConfig()
		invalidateModPreviews()
	})

	it('показывает файлы и открывает трак', async () => {
		const onOpen = vi.fn()

		render(
			<AntApp>
				<ListsPage
					load={async () => [file('ank_mk38', { truckType: 'OFFROAD' })]}
					onOpen={onOpen}
				/>
			</AntApp>
		)

		await userEvent.click(await screen.findByText('ANK MK38'))

		expect(onOpen).toHaveBeenCalledWith('ank_mk38', 'truck', null)
	})

	it('переключает избранное из контекстного меню', async () => {
		const toggle = vi.fn(async () => true)

		render(
			<AntApp>
				<ListsPage
					lists={async () => ({ favorites: [], edited: [] })}
					load={async () => [file('ank_mk38')]}
					toggle={toggle}
					onOpen={() => {}}
				/>
			</AntApp>
		)

		fireEvent.contextMenu(await screen.findByText('ANK MK38'))
		await userEvent.click(await screen.findByText('Добавить в избранное'))

		expect(toggle).toHaveBeenCalledWith('ank_mk38')
	})

	it('показывает игровой перевод названия', async () => {
		render(
			<AntApp>
				<ListsPage
					lists={async () => ({ favorites: [], edited: [] })}
					texts={async () => ({ main: { UI_NAME: 'Разведчик' }, mods: {} })}
					load={async () => [file('ank_mk38', { uiName: 'UI_NAME' })]}
					onOpen={() => {}}
				/>
			</AntApp>
		)

		expect(await screen.findByText('Разведчик')).toBeInTheDocument()
		expect(screen.queryByText('ANK MK38')).not.toBeInTheDocument()
	})

	it('показывает литеральный UiName, если перевода нет', async () => {
		render(
			<AntApp>
				<ListsPage
					lists={async () => ({ favorites: [], edited: [] })}
					texts={async () => ({ main: {}, mods: {} })}
					load={async () => [file('mod_truck', { modName: 'my_mod', uiName: 'Keny C-500' })]}
					onOpen={() => {}}
				/>
			</AntApp>
		)

		expect(await screen.findByText('Keny C-500')).toBeInTheDocument()
		expect(screen.queryByText('MOD TRUCK')).not.toBeInTheDocument()
	})

	it('показывает только избранное без повторной загрузки', async () => {
		const load = vi.fn(async () => [file('ank_mk38'), file('kenworth_963')])

		render(
			<AntApp>
				<ListsPage
					lists={async () => ({ favorites: ['kenworth_963'], edited: [] })}
					load={load}
					onOpen={() => {}}
				/>
			</AntApp>
		)

		expect(await screen.findByText('ANK MK38')).toBeInTheDocument()

		await userEvent.click(screen.getByText('Все источники'))
		await userEvent.click(await screen.findByText('Избранное'))

		expect(screen.queryByText('ANK MK38')).not.toBeInTheDocument()
		expect(screen.getByText('KENWORTH 963')).toBeInTheDocument()
		expect(load).toHaveBeenCalledTimes(1)
	})

	it('переключает категорию на прицепы', async () => {
		const load = vi.fn(async (category: 'trucks' | 'trailers') => [
			category === 'trailers' ? file('scout_trailer_flatbed_1') : file('ank_mk38')
		])

		render(
			<AntApp>
				<ListsPage load={load} onOpen={() => {}} />
			</AntApp>
		)

		expect(await screen.findByText('ANK MK38')).toBeInTheDocument()

		await userEvent.click(screen.getByText('Автомобили'))
		await userEvent.click(await screen.findByText('Прицепы'))

		expect(await screen.findByText('SCOUT TRAILER FLATBED 1')).toBeInTheDocument()
		expect(load).toHaveBeenLastCalledWith('trailers')
	})

	it('переключает карточки и список', async () => {
		const { container } = render(
			<AntApp>
				<ListsPage
					lists={async () => ({ favorites: [], edited: [] })}
					load={async () => [file('ank_mk38', { truckType: 'OFFROAD' })]}
					onOpen={() => {}}
				/>
			</AntApp>
		)

		expect(await screen.findByText('ANK MK38')).toBeInTheDocument()
		expect(container.querySelector('.lists-cards')).not.toBeNull()

		await userEvent.click(screen.getByRole('button', { name: 'mode' }))

		expect(container.querySelector('.lists-rows')).not.toBeNull()
		expect(container.querySelector('.lists-cards')).toBeNull()
	})

	it('сворачивает панель фильтров', async () => {
		const { container } = render(
			<AntApp>
				<ListsPage
					lists={async () => ({ favorites: [], edited: [] })}
					load={async () => [file('ank_mk38')]}
					onOpen={() => {}}
				/>
			</AntApp>
		)

		expect(await screen.findByText('ANK MK38')).toBeInTheDocument()

		const reveal = container.querySelector('.lists-filters-reveal')

		await userEvent.click(screen.getByRole('button', { name: 'filters' }))

		expect(reveal).toHaveAttribute('aria-hidden', 'true')

		await userEvent.click(screen.getByRole('button', { name: 'filters' }))

		expect(reveal).toHaveAttribute('aria-hidden', 'false')
		expect(screen.getByPlaceholderText('Поиск по имени')).toBeInTheDocument()
	})

	it('открывает управление модами из списка модов', async () => {
		const mods = {
			list: vi.fn(async () => []),
			find: vi.fn(async () => []),
			add: vi.fn(async () => []),
			remove: vi.fn(async () => []),
			sync: vi.fn(async () => ({ mods: [], cancelled: false }))
		}

		render(
			<AntApp>
				<ListsPage
					lists={async () => ({ favorites: [], edited: [] })}
					load={async () => [file('mod_truck', { modName: 'my_mod' })]}
					mods={mods}
					onOpen={() => {}}
				/>
			</AntApp>
		)

		expect(await screen.findByText('MOD TRUCK')).toBeInTheDocument()

		await userEvent.click(screen.getByText('Все источники'))
		await userEvent.click(await screen.findByText('Моды'))
		await userEvent.click(await screen.findByRole('button', { name: 'Изменить' }))

		expect(await screen.findByText('Моды не добавлены')).toBeInTheDocument()
		expect(mods.list).toHaveBeenCalledTimes(1)
	})

	it('добавляет выбранный мод из найденных', async () => {
		const candidate = { name: 'found_mod', path: 'D:/mods/found_mod.pak' }
		const mods = {
			list: vi.fn(async () => []),
			find: vi.fn(async () => [candidate]),
			add: vi.fn(async () => [{
				fileName: 'found_mod.pak',
				name: 'found_mod',
				path: candidate.path,
				size: 1
			}]),
			remove: vi.fn(async () => []),
			sync: vi.fn(async () => ({ mods: [], cancelled: false }))
		}

		render(
			<AntApp>
				<ListsPage
					lists={async () => ({ favorites: [], edited: [] })}
					load={async () => [file('mod_truck', { modName: 'my_mod' })]}
					mods={mods}
					onOpen={() => {}}
				/>
			</AntApp>
		)

		expect(await screen.findByText('MOD TRUCK')).toBeInTheDocument()

		await userEvent.click(screen.getByText('Все источники'))
		await userEvent.click(await screen.findByText('Моды'))
		await userEvent.click(await screen.findByRole('button', { name: 'Изменить' }))

		await userEvent.click(await screen.findByText('found_mod.pak'))
		await userEvent.click(screen.getByRole('button', { name: 'Добавить выбранные' }))

		await waitFor(() => expect(mods.add).toHaveBeenCalledWith(candidate.path))
	})

	it('показывает отмену синхронизации модов, а не ошибку', async () => {
		const mods = {
			list: vi.fn(async () => []),
			find: vi.fn(async () => []),
			add: vi.fn(async () => []),
			remove: vi.fn(async () => []),
			sync: vi.fn(async () => ({ mods: [], cancelled: true }))
		}

		render(
			<AntApp>
				<ListsPage
					lists={async () => ({ favorites: [], edited: [] })}
					load={async () => [file('mod_truck', { modName: 'my_mod' })]}
					mods={mods}
					onOpen={() => {}}
				/>
			</AntApp>
		)

		expect(await screen.findByText('MOD TRUCK')).toBeInTheDocument()

		await userEvent.click(screen.getByText('Все источники'))
		await userEvent.click(await screen.findByText('Моды'))
		await userEvent.click(await screen.findByRole('button', { name: 'Изменить' }))
		await screen.findByText('Моды не добавлены')
		console.log('BUTTONS', screen.getAllByRole('button').map(node => node.textContent))
		await userEvent.click(await screen.findByRole('button', { name: /Обновить моды/ }))

		expect(await screen.findByText('Операция отменена. Уже выполненные шаги сохранены.'))
			.toBeInTheDocument()
	})

	it('перечитывает файлы и тексты после изменения модов', async () => {
		const load = vi.fn(async () => [file('mod_truck', { modName: 'my_mod', uiName: 'MOD_TRUCK' })])
		const texts = vi.fn()
			.mockResolvedValueOnce({ main: {}, mods: {} })
			.mockResolvedValueOnce({ main: {}, mods: { my_mod: { MOD_TRUCK: 'Трак из мода' } } })
		const mods: ModsClient = {
			list: vi.fn(async () => []),
			find: vi.fn(async () => []),
			add: vi.fn(async () => []),
			remove: vi.fn(async () => []),
			sync: vi.fn(async () => ({ mods: [], cancelled: false }))
		}

		render(
			<AntApp>
				<ListsPage
					lists={async () => ({ favorites: [], edited: [] })}
					load={load}
					texts={texts}
					mods={mods}
					onOpen={() => {}}
				/>
			</AntApp>
		)

		expect(await screen.findByText('MOD_TRUCK')).toBeInTheDocument()

		await userEvent.click(screen.getByText('Все источники'))
		await userEvent.click(await screen.findByText('Моды'))
		await userEvent.click(await screen.findByRole('button', { name: 'Изменить' }))
		await screen.findByText('Моды не добавлены')
		await userEvent.click(await screen.findByRole('button', { name: /Обновить моды/ }))

		expect(await screen.findByText('Трак из мода')).toBeInTheDocument()
		expect(texts).toHaveBeenCalledTimes(2)
		expect(load).toHaveBeenCalledTimes(2)
	})

	it('сбрасывает кэш превью модов после синхронизации', async () => {
		vi.mocked(ModsApi.modPreview).mockResolvedValue('data:image/png;base64,AAAA')
		const load = vi.fn(async () => [file('mod_truck', {
			modName: 'my_mod',
			uiIcon: 'shopImgModScout'
		})])
		const mods: ModsClient = {
			list: vi.fn(async () => []),
			find: vi.fn(async () => []),
			add: vi.fn(async () => []),
			remove: vi.fn(async () => []),
			sync: vi.fn(async () => ({ mods: [], cancelled: false }))
		}

		render(
			<AntApp>
				<ListsPage
					lists={async () => ({ favorites: [], edited: [] })}
					load={load}
					mods={mods}
					onOpen={() => {}}
				/>
			</AntApp>
		)

		expect(await screen.findByText('MOD TRUCK')).toBeInTheDocument()
		await waitFor(() => expect(ModsApi.modPreview).toHaveBeenCalledTimes(1))

		await userEvent.click(screen.getByText('Все источники'))
		await userEvent.click(await screen.findByText('Моды'))
		await userEvent.click(await screen.findByRole('button', { name: 'Изменить' }))
		await screen.findByText('Моды не добавлены')
		await userEvent.click(await screen.findByRole('button', { name: /Обновить моды/ }))

		// Обновлённый мод должен показать новую картинку: кэш сброшен, файлы перечитаны.
		await waitFor(() => expect(ModsApi.modPreview).toHaveBeenCalledTimes(2))
	})

	it('показывает заглушку до загрузки файлов', async () => {
		let resolve: (files: VehicleFile[]) => void = () => {}
		const load = () => new Promise<VehicleFile[]>(resolveFiles => {
			resolve = resolveFiles
		})
		const { container } = render(
			<AntApp>
				<ListsPage load={load} onOpen={() => {}} />
			</AntApp>
		)

		expect(container.querySelectorAll('.lists-skeleton-card')).toHaveLength(9)

		await act(async () => {
			resolve([file('ank_mk38')])
		})

		expect(await screen.findByText('ANK MK38')).toBeInTheDocument()
		expect(container.querySelector('.lists-skeleton-card')).toBeNull()
	})

	it('переиспользует загруженные файлы при повторном открытии', async () => {
		const load = vi.fn(async () => [file('ank_mk38')])
		const first = render(
			<AntApp>
				<ListsPage load={load} onOpen={() => {}} />
			</AntApp>
		)

		expect(await screen.findByText('ANK MK38')).toBeInTheDocument()
		expect(load).toHaveBeenCalledTimes(1)

		first.unmount()

		render(
			<AntApp>
				<ListsPage load={load} onOpen={() => {}} />
			</AntApp>
		)

		expect(await screen.findByText('ANK MK38')).toBeInTheDocument()
		expect(load).toHaveBeenCalledTimes(1)
	})

	it('сбрасывает кэш файлов при новом filesRevision только на активном экране', async () => {
		const load = vi.fn(async () => [file('ank_mk38')])
		const page = (active: boolean, revision: number) => (
			<AntApp>
				<ListsPage active={active} filesRevision={revision} load={load} onOpen={() => {}} />
			</AntApp>
		)
		const view = render(page(true, 0))

		expect(await screen.findByText('ANK MK38')).toBeInTheDocument()
		expect(load).toHaveBeenCalledTimes(1)

		// Сохранение в скрытом редакторе: список не перечитывается.
		view.rerender(page(false, 1))

		expect(load).toHaveBeenCalledTimes(1)

		// Возврат на экран: кэш сброшен и файлы запрошены заново.
		view.rerender(page(true, 1))

		await waitFor(() => expect(load).toHaveBeenCalledTimes(2))
	})

	it('подсвечивает совпадение поиска', async () => {
		const { container } = render(
			<AntApp>
				<ListsPage
					lists={async () => ({ favorites: [], edited: [] })}
					load={async () => [file('ank_mk38')]}
					onOpen={() => {}}
				/>
			</AntApp>
		)

		expect(await screen.findByText('ANK MK38')).toBeInTheDocument()

		await userEvent.type(screen.getByPlaceholderText('Поиск по имени'), 'mk3')

		expect(container.querySelector('.lists-match')?.textContent).toBe('MK3')
	})

	it('находит трак по названию с пробелом', async () => {
		const { container } = render(
			<AntApp>
				<ListsPage
					lists={async () => ({ favorites: [], edited: [] })}
					load={async () => [
						file('western_star_6900xd', { uiName: 'UI_WESTERN_STAR' }),
						file('ank_mk38', { uiName: 'UI_ANK' })
					]}
					texts={async () => ({
						main: { UI_WESTERN_STAR: 'Western Star 6900XD', UI_ANK: 'ANK MK38' },
						mods: {}
					})}
					onOpen={() => {}}
				/>
			</AntApp>
		)

		expect(await screen.findByText('Western Star 6900XD')).toBeInTheDocument()

		await userEvent.type(screen.getByPlaceholderText('Поиск по имени'), 'western star')

		expect(container.querySelector('[data-vehicle="western_star_6900xd"]')).toBeInTheDocument()
		expect(container.querySelector('[data-vehicle="ank_mk38"]')).not.toBeInTheDocument()
	})

	it('экспортирует файл из контекстного меню', async () => {
		const fake = actions()

		render(
			<AntApp>
				<ListsPage
					lists={async () => ({ favorites: [], edited: [] })}
					load={async () => [file('ank_mk38')]}
					actions={fake}
					onOpen={() => {}}
				/>
			</AntApp>
		)

		fireEvent.contextMenu(await screen.findByText('ANK MK38'))
		await userEvent.click(await screen.findByText('Экспорт'))

		const dialog = await screen.findByRole('dialog')

		expect(within(dialog).getByText('Экспорт в .epf')).toBeInTheDocument()
		expect(fake.export).not.toHaveBeenCalled()

		await userEvent.click(within(dialog).getByRole('button', { name: 'Экспортировать' }))

		expect(fake.export).toHaveBeenCalledWith(
			{ name: 'ank_mk38', kind: 'truck', modName: null },
			DEFAULT_SCOPE
		)
		expect(await screen.findByText('Экспортировано атрибутов: 3')).toBeInTheDocument()
	})

	it('не открывает файл импорта, если состав не подтверждён', async () => {
		const fake = actions()

		render(
			<AntApp>
				<ListsPage
					lists={async () => ({ favorites: [], edited: [] })}
					load={async () => [file('ank_mk38')]}
					actions={fake}
					onOpen={() => {}}
				/>
			</AntApp>
		)

		fireEvent.contextMenu(await screen.findByText('ANK MK38'))
		await userEvent.click(await screen.findByText('Импорт'))

		const dialog = await screen.findByRole('dialog')

		await userEvent.click(within(dialog).getByRole('button', { name: 'Отмена' }))

		expect(fake.import).not.toHaveBeenCalled()
	})

	it('открывает модалку массового обмена из шапки', async () => {
		render(
			<AntApp>
				<ListsPage
					lists={async () => ({ favorites: [], edited: [] })}
					load={async () => [file('ank_mk38')]}
					transfer={transferClient()}
					onOpen={() => {}}
				/>
			</AntApp>
		)

		await userEvent.click(await screen.findByLabelText('transfer'))

		expect(await screen.findByText('Импорт и экспорт')).toBeInTheDocument()
		expect(screen.getByText('Выбрать файлы .epf')).toBeInTheDocument()
		expect(screen.getByText('Сохранить в один файл .epf')).toBeInTheDocument()
	})

	it('показывает окно импорта, пока файл записывается', async () => {
		let done: (count: number) => void = () => {}

		const fake = actions({
			import: vi.fn((_target: VehicleTarget, _scope: EpfScope, onStart?: () => void) => {
				onStart?.()

				return new Promise<number | null>(resolve => {
					done = resolve
				})
			})
		})

		render(
			<AntApp>
				<ListsPage
					lists={async () => ({ favorites: [], edited: [] })}
					load={async () => [file('ank_mk38')]}
					actions={fake}
					onOpen={() => {}}
				/>
			</AntApp>
		)

		fireEvent.contextMenu(await screen.findByText('ANK MK38'))
		await userEvent.click(await screen.findByText('Импорт'))

		const dialog = await screen.findByRole('dialog')

		await userEvent.click(within(dialog).getByRole('button', { name: 'Импортировать' }))

		expect(fake.import).toHaveBeenCalledWith(
			{ name: 'ank_mk38', kind: 'truck', modName: null },
			DEFAULT_SCOPE,
			expect.any(Function)
		)
		expect(await screen.findByText('Сборка архива…')).toBeInTheDocument()

		await act(async () => {
			done(2)
		})

		expect(await screen.findByText('Импортировано атрибутов: 2')).toBeInTheDocument()
		await waitFor(() => expect(screen.queryByText('Сборка архива…')).not.toBeInTheDocument())
	})

	it('сбрасывает файл и показывает число полей', async () => {
		const fake = actions()
		const unmark = vi.fn(async () => true)

		render(
			<AntApp>
				<ListsPage
					lists={async () => ({ favorites: [], edited: ['ank_mk38'] })}
					load={async () => [file('ank_mk38')]}
					actions={fake}
					unmark={unmark}
					onOpen={() => {}}
				/>
			</AntApp>
		)

		fireEvent.contextMenu(await screen.findByText('ANK MK38'))
		await userEvent.click(await screen.findByText('Сбросить'))

		const dialog = await screen.findByRole('dialog')

		await userEvent.click(dialog.querySelector('.ant-btn-dangerous') as HTMLElement)

		expect(fake.reset).toHaveBeenCalledWith({ name: 'ank_mk38', kind: 'truck', modName: null })
		expect(unmark).toHaveBeenCalledWith('ank_mk38')
		expect(await screen.findByText('Сброшено полей: 2')).toBeInTheDocument()
	})

	it('снимает метку, если параметры уже совпадают', async () => {
		const fake = actions({ reset: vi.fn(async () => report({ changed: 0 })) })
		const unmark = vi.fn(async () => true)

		render(
			<AntApp>
				<ListsPage
					lists={async () => ({ favorites: [], edited: ['ank_mk38'] })}
					load={async () => [file('ank_mk38')]}
					actions={fake}
					unmark={unmark}
					onOpen={() => {}}
				/>
			</AntApp>
		)

		fireEvent.contextMenu(await screen.findByText('ANK MK38'))
		await userEvent.click(await screen.findByText('Сбросить'))

		const dialog = await screen.findByRole('dialog')

		await userEvent.click(dialog.querySelector('.ant-btn-dangerous') as HTMLElement)

		expect(unmark).toHaveBeenCalledWith('ank_mk38')
		expect(await screen.findByText('Параметры уже соответствуют значениям игры')).toBeInTheDocument()
	})

	it('не снимает метку, если значений по умолчанию нет', async () => {
		const fake = actions({
			reset: vi.fn(async () => report({ changed: 0, hasDefaults: false, canUnmark: false }))
		})
		const unmark = vi.fn(async () => true)

		render(
			<AntApp>
				<ListsPage
					lists={async () => ({ favorites: [], edited: ['ank_mk38'] })}
					load={async () => [file('ank_mk38')]}
					actions={fake}
					unmark={unmark}
					onOpen={() => {}}
				/>
			</AntApp>
		)

		fireEvent.contextMenu(await screen.findByText('ANK MK38'))
		await userEvent.click(await screen.findByText('Сбросить'))

		const dialog = await screen.findByRole('dialog')

		await userEvent.click(dialog.querySelector('.ant-btn-dangerous') as HTMLElement)

		expect(unmark).not.toHaveBeenCalled()
		expect(await screen.findByText('Для этого файла нет значений по умолчанию')).toBeInTheDocument()
	})

	it('предупреждает, что для мода умолчаний нет', async () => {
		const fake = actions({
			reset: vi.fn(async () => report({ changed: 0, hasDefaults: false, canUnmark: false }))
		})
		const unmark = vi.fn(async () => true)

		render(
			<AntApp>
				<ListsPage
					lists={async () => ({ favorites: [], edited: ['mod_truck'] })}
					load={async () => [file('mod_truck', { modName: 'my_mod' })]}
					actions={fake}
					unmark={unmark}
					onOpen={() => {}}
				/>
			</AntApp>
		)

		fireEvent.contextMenu(await screen.findByText('MOD TRUCK'))
		await userEvent.click(await screen.findByText('Сбросить'))

		const dialog = await screen.findByRole('dialog')

		await userEvent.click(dialog.querySelector('.ant-btn-dangerous') as HTMLElement)

		expect(unmark).not.toHaveBeenCalled()
		expect(await screen.findByText('Для файлов мода значений по умолчанию нет')).toBeInTheDocument()
	})

	it('показывает предупреждение об изменившемся архиве', async () => {
		const archive = 'D:/Games/initial.pak'

		registerConfig({ initialPath: archive })

		const guard = {
			status: vi.fn(async () => ({
				path: archive,
				state: 'changed' as const,
				previousInitial: false,
				editedCount: 0,
				markerPresent: false,
				writable: true,
				gameRunning: false
			})),
			refresh: vi.fn(),
			subscribe: vi.fn(async () => () => {}),
			reload: vi.fn()
		}
		const fake = actions({
			reset: vi.fn(async () => {
				throw new CommandFailure({ code: 'archiveChanged', message: 'архив изменился', path: null })
			})
		})
		const unmark = vi.fn(async () => true)

		render(
			<AntApp>
				<ArchiveGuardProvider client={guard}>
					<ListsPage
						lists={async () => ({ favorites: [], edited: [] })}
						load={async () => [file('ank_mk38')]}
						actions={fake}
						unmark={unmark}
						onOpen={() => {}}
					/>
				</ArchiveGuardProvider>
			</AntApp>
		)

		expect(await screen.findByText('Архив изменился')).toBeInTheDocument()

		await userEvent.click(screen.getByRole('button', { name: 'Отмена' }))

		await waitFor(() => expect(screen.queryByText('Архив изменился')).not.toBeInTheDocument())

		fireEvent.contextMenu(await screen.findByText('ANK MK38'))
		await userEvent.click(await screen.findByText('Сбросить'))

		const dialog = await screen.findByRole('dialog')

		await userEvent.click(dialog.querySelector('.ant-btn-dangerous') as HTMLElement)

		expect(await screen.findByText('Архив изменился')).toBeInTheDocument()
		expect(unmark).not.toHaveBeenCalled()
	})
})

describe('действия импорта', () => {
	beforeEach(() => {
		vi.mocked(open).mockReset()
		vi.mocked(save).mockReset()
	})

	it('передаёт состав, сохраняет документ командой и сообщает о начале записи', async () => {
		const importEpf = vi.fn(async () => ({
			path: 'ank_mk38.epf',
			attributes: 4,
			actions: 1,
			skipped: 0,
			related: 1,
			addons: 0,
			missingRelated: 0,
			missingAddons: 0,
			shared: 0,
			overridden: 0,
			revision: 1,
			dirty: false,
			documents: []
		}))
		const fake = client({ importEpf })
		const session = createVehicleActions(fake)
		const onStart = vi.fn()
		const scope = { ...DEFAULT_SCOPE, actions: false }

		vi.mocked(open).mockResolvedValue('ank_mk38.epf')

		const count = await session.import(
			{ name: 'ank_mk38', kind: 'truck', modName: null },
			scope,
			onStart
		)

		expect(onStart).toHaveBeenCalledTimes(1)
		expect(importEpf).toHaveBeenCalledWith('doc-1', 'ank_mk38.epf', scope, true)
		// Запись графа и архива — внутри команды: отдельный session.save не нужен.
		expect(fake.save).not.toHaveBeenCalled()
		expect(count).toBe(4)
		expect(fake.close).toHaveBeenCalledWith('doc-1', true)
	})

	it('не начинает запись, если файл не выбран', async () => {
		const fake = client()
		const session = createVehicleActions(fake)
		const onStart = vi.fn()

		vi.mocked(open).mockResolvedValue(null)

		const count = await session.import(
			{ name: 'ank_mk38', kind: 'truck', modName: null },
			DEFAULT_SCOPE,
			onStart
		)

		expect(count).toBeNull()
		expect(onStart).not.toHaveBeenCalled()
		expect(fake.importEpf).not.toHaveBeenCalled()
	})

	it('экспортирует с выбранным составом', async () => {
		const fake = client()
		const session = createVehicleActions(fake)
		const scope = { ...DEFAULT_SCOPE, related: false, addons: false }

		vi.mocked(save).mockResolvedValue('ank_mk38.epf')

		const count = await session.export(
			{ name: 'ank_mk38', kind: 'truck', modName: null },
			scope
		)

		expect(fake.exportEpf).toHaveBeenCalledWith('doc-1', 'ank_mk38.epf', scope)
		expect(count).toBe(3)
		expect(fake.close).toHaveBeenCalledWith('doc-1', true)
	})
})

describe('действия сброса', () => {
	beforeEach(() => {
		addonsMocks.loadAddons.mockReset()
		addonsMocks.loadAddons.mockResolvedValue([])
	})

	it('сбрасывает значения, действия и сохраняет файл', async () => {
		const fake = client()
		const session = createVehicleActions(fake)

		const result = await session.reset({ name: 'ank_mk38', kind: 'truck', modName: null })

		expect(fake.readTruck).toHaveBeenCalledWith('doc-1')
		expect(fake.resetActions).toHaveBeenCalledWith('doc-1')
		expect(fake.resetDefaults).toHaveBeenCalledWith('doc-1')
		expect(result.changed).toBe(2)
		expect(result.actionsChanged).toBe(1)
		expect(result.canUnmark).toBe(true)
		expect(fake.saveAll).toHaveBeenCalledWith(true)
		expect(fake.close).toHaveBeenCalledWith('doc-1', true)
	})

	it('не сохраняет файл, если ничего не изменилось', async () => {
		const fake = client({
			resetActions: vi.fn(async () => actionReport({ changed: 0, dirty: false })),
			resetDefaults: vi.fn(async () => defaultsReport({ changed: 0, dirty: false }))
		})
		const session = createVehicleActions(fake)

		await session.reset({ name: 'ank_mk38', kind: 'truck', modName: null })

		expect(fake.saveAll).not.toHaveBeenCalled()
	})

	it('сбрасывает установленные аддоны и закрывает их', async () => {
		addonsMocks.loadAddons.mockResolvedValue([{
			name: 'addon',
			path: 'D:\\data\\addon.xml',
			archiveName: '[media]\\classes\\trucks\\addons\\addon.xml',
			uiName: null,
			installType: 'FrameAddon',
			tuning: false,
			installed: true,
			dlc: null,
			modName: null
		}])
		const fake = client()
		const session = createVehicleActions(fake)

		await session.reset({ name: 'ank_mk38', kind: 'truck', modName: null })

		expect(fake.openAt).toHaveBeenCalledWith('D:\\data\\addon.xml')
		expect(fake.resetDefaults).toHaveBeenCalledWith('doc-addon')
		expect(fake.close).toHaveBeenCalledWith('doc-addon', true)
	})
})

describe('фильтры списка', () => {
	const files = [
		file('ank_mk38', { truckType: 'OFFROAD' }),
		file('kenworth_963', { dlc: 'dlc_10', truckType: 'HEAVY' }),
		file('mod_truck', { modName: 'my_mod' })
	]

	it('определяет источник файла', () => {
		expect(files.map(vehicleSource)).toEqual(['main', 'dlc', 'mods'])
	})

	it('фильтрует по источнику, классу и имени', () => {
		expect(filterVehicles(files, { source: 'dlc', truckType: '', search: '' })).toEqual([files[1]])
		expect(filterVehicles(files, { source: 'all', truckType: 'OFFROAD', search: '' })).toEqual([files[0]])
		expect(filterVehicles(files, { source: 'all', truckType: '', search: 'ANk' })).toEqual([files[0]])
	})

	it('находит файл по названию с пробелом и по имени с `_`', () => {
		const named = [
			file('western_star_6900xd', { uiName: 'UI_WESTERN_STAR' }),
			file('ank_mk38', { uiName: 'UI_ANK' })
		]
		const texts: GameTexts = {
			main: { UI_WESTERN_STAR: 'Western Star 6900XD', UI_ANK: 'ANK MK38' },
			mods: {}
		}
		const label = (item: VehicleFile) => vehicleName(item, texts)

		expect(filterVehicles(named, {
			source: 'all',
			truckType: '',
			search: 'western star',
			label
		})).toEqual([named[0]])
		expect(filterVehicles(named, {
			source: 'all',
			truckType: '',
			search: 'western_star',
			label
		})).toEqual([named[0]])
		expect(filterVehicles(named, {
			source: 'all',
			truckType: '',
			search: 'star 6900',
			label
		})).toEqual([named[0]])
		expect(filterVehicles(named, {
			source: 'all',
			truckType: '',
			search: 'mk38',
			label
		})).toEqual([named[1]])
	})

	it('не путает слова запроса с разными названиями', () => {
		const named = [file('ank_mk38'), file('kenworth_963')]

		expect(filterVehicles(named, { source: 'all', truckType: '', search: 'ank 963' })).toEqual([])
	})

	it('фильтрует по избранному и изменённым', () => {
		expect(filterVehicles(files, {
			source: 'favorites',
			truckType: '',
			search: '',
			favorites: new Set(['mod_truck'])
		})).toEqual([files[2]])
		expect(filterVehicles(files, {
			source: 'edited',
			truckType: '',
			search: '',
			edited: new Set(['ank_mk38'])
		})).toEqual([files[0]])
	})

	it('сортирует по источнику и имени', () => {
		expect(sortVehicles([files[2], files[1], files[0]]).map(item => item.name))
			.toEqual(['ank_mk38', 'kenworth_963', 'mod_truck'])
	})
})

describe('подсветка поиска', () => {
	/** Текст отрезков без разметки: склейка обязана дать исходное название. */
	const plain = (text: string, search: string) => searchSegments(text, search)
		.map(segment => segment.text)
		.join('')

	it('подсвечивает запрос целиком, если он идёт подряд', () => {
		expect(searchSegments('Western Star 6900XD', 'western star')).toEqual([
			{ text: 'Western Star', match: true },
			{ text: ' 6900XD', match: false }
		])
	})

	it('подсвечивает слова по отдельности, когда подряд их нет', () => {
		expect(searchSegments('ZiKZ 5368', 'zikz 6')).toEqual([
			{ text: 'ZiKZ', match: true },
			{ text: ' 53', match: false },
			{ text: '6', match: true },
			{ text: '8', match: false }
		])
	})

	it('считает `_` разделителем, как фильтр списка', () => {
		expect(searchSegments('western_star_6900', 'star 6900')).toEqual([
			{ text: 'western_', match: false },
			{ text: 'star_6900', match: true }
		])
		expect(plain('western_star_6900', 'western_star')).toBe('western_star_6900')
	})

	it('не подсвечивает то, чего нет в названии', () => {
		expect(searchSegments('ZiKZ 5368', 'kenworth')).toEqual([{ text: 'ZiKZ 5368', match: false }])
		expect(searchSegments('ZiKZ 5368', '  ')).toEqual([{ text: 'ZiKZ 5368', match: false }])
	})

	it('сливает пересекающиеся слова и повторные вхождения', () => {
		expect(searchSegments('605R 605R', '60 605')).toEqual([
			{ text: '605', match: true },
			{ text: 'R ', match: false },
			{ text: '605', match: true },
			{ text: 'R', match: false }
		])
	})
})

describe('название автомобиля', () => {
	const texts: GameTexts = {
		main: { UI_ANK: 'Анк МК38' },
		mods: { my_mod: { UI_ANK: 'Анк из мода' } }
	}

	it('берёт перевод игры и мода', () => {
		expect(vehicleName(file('ank_mk38', { uiName: 'UI_ANK' }), texts)).toBe('Анк МК38')
		expect(vehicleName(file('ank_mk38', { uiName: 'UI_ANK', modName: 'my_mod' }), texts))
			.toBe('Анк из мода')
	})

	it('оставляет ключ без перевода и имя файла без `UiName`', () => {
		expect(vehicleName(file('ank_mk38', { uiName: 'UI_UNKNOWN' }), texts)).toBe('UI_UNKNOWN')
		expect(vehicleName(file('ank_mk38'), texts)).toBe('ANK MK38')
	})
})

describe('VehicleItem', () => {
	const texts = LOCALES[Lang.ru].lists

	beforeEach(() => {
		invalidateModPreviews()
		vi.mocked(ModsApi.modPreview).mockReset()
	})

	/** Рисует элемент списка в нужном виде. */
	function item(fileValue: VehicleFile, mode: ListMode = 'cards', search = '', name = 'Название') {
		return (
			<AntApp>
				<VehicleItem
					file={fileValue}
					category="trucks"
					mode={mode}
					name={name}
					typeLabel={null}
					favorite={false}
					edited={false}
					search={search}
					texts={texts}
					onOpen={() => {}}
					onToggleFavorite={() => {}}
					onExport={() => {}}
					onImport={() => {}}
					onReset={() => {}}
				/>
			</AntApp>
		)
	}

	it('рисует PNG мода из ответа команды и метку «Мод»', async () => {
		vi.mocked(ModsApi.modPreview).mockResolvedValue('data:image/png;base64,AAAA')

		const { container } = render(item(file('mod_truck', {
			modName: 'my_mod',
			uiIcon: 'shopImgModScout'
		})))

		await waitFor(() => expect(container.querySelector('.lists-card-image'))
			.toHaveAttribute('src', 'data:image/png;base64,AAAA'))
		expect(ModsApi.modPreview).toHaveBeenCalledWith('my_mod', 'shopImgModScout')
		expect(screen.getByText('Мод')).toBeInTheDocument()
	})

	it('показывает заглушку категории, если картинки мода нет', async () => {
		vi.mocked(ModsApi.modPreview).mockResolvedValue(null)

		const { container } = render(item(file('mod_truck', {
			modName: 'my_mod',
			uiIcon: 'missing'
		})))

		await waitFor(() => expect(ModsApi.modPreview).toHaveBeenCalledTimes(1))
		expect(container.querySelector('.lists-card-image')?.getAttribute('src'))
			.toContain('default.webp')
	})

	it('берёт картинку из сборки для файла без мода', () => {
		const { container } = render(item(file('ank_mk38')))

		expect(container.querySelector('.lists-card-image')?.getAttribute('src'))
			.toContain('ank_mk38.webp')
		expect(ModsApi.modPreview).not.toHaveBeenCalled()
		expect(screen.queryByText('Мод')).not.toBeInTheDocument()
	})

	it('рисует превью мода в строке списка', async () => {
		vi.mocked(ModsApi.modPreview).mockResolvedValue('data:image/png;base64,BBBB')

		const { container } = render(item(file('mod_truck', {
			modName: 'my_mod',
			uiIcon: 'shopImgModScout'
		}), 'list'))

		await waitFor(() => expect(container.querySelector('.lists-row-image'))
			.toHaveAttribute('src', 'data:image/png;base64,BBBB'))
		expect(container.querySelector('.lists-row-tags .lists-mark-mod')).not.toBeNull()
	})

	it('подсвечивает слова поиска, даже если они не идут подряд', () => {
		const { container } = render(item(file('zikz_5368'), 'cards', 'zikz 6', 'ZiKZ 5368'))

		expect([...container.querySelectorAll('.lists-match')].map(node => node.textContent))
			.toEqual(['ZiKZ', '6'])
		expect(container.querySelector('.lists-card-title')?.textContent).toBe('ZiKZ 5368')
	})

	it('не подсвечивает ничего без поиска', () => {
		const { container } = render(item(file('zikz_5368'), 'cards', '', 'ZiKZ 5368'))

		expect(container.querySelectorAll('.lists-match')).toHaveLength(0)
		expect(container.querySelector('.lists-card-title')?.textContent).toBe('ZiKZ 5368')
	})
})
