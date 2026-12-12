import type * as AddonsApi from '@/api/addons'
import type { DocumentClient } from '@/api/documents'
import { registerConfig } from '@/config'
import { EditorPage } from '@/pages/editor'
import {
	DEFAULT_SCOPE,
	actionReport,
	createDocumentClient as client,
	defaultsReport,
	documentInfo,
	importReport,
	trailer,
	truck,
	truckWithEngines
} from '@/tests/fixtures/editor'
import { waitSaveFinished } from '@/tests/fixtures/save'
import { open, save } from '@tauri-apps/plugin-dialog'
import { App as AntApp } from 'antd'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

const mocks = vi.hoisted(() => ({
	loadAddons: vi.fn(),
	unmarkEdited: vi.fn()
}))

vi.mock('@tauri-apps/plugin-dialog', () => ({
	open: vi.fn(),
	save: vi.fn()
}))

vi.mock('@/api/addons', async importOriginal => {
	const actual = await importOriginal<typeof AddonsApi>()

	return { ...actual, loadAddons: mocks.loadAddons }
})

vi.mock('@/api/lists', () => ({ unmarkEdited: mocks.unmarkEdited }))

describe('EditorPage', () => {
	beforeEach(() => {
		registerConfig()
		mocks.loadAddons.mockReset()
		mocks.loadAddons.mockResolvedValue([])
		mocks.unmarkEdited.mockReset()
		mocks.unmarkEdited.mockResolvedValue(true)
	})

	it('открывает трак и показывает группы параметров', async () => {
		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={client()} onBack={() => {}} />
			</AntApp>
		)

		expect(await screen.findByText('Разблокировка')).toBeInTheDocument()
		expect(screen.getByText('ANK MK38')).toBeInTheDocument()
		expect(screen.getByText('Дополнительно')).toBeInTheDocument()
		expect(screen.queryByText('Цена')).not.toBeInTheDocument()

		await userEvent.click(screen.getByRole('button', { name: 'Разблокировка' }))

		expect(await screen.findByText('Цена')).toBeInTheDocument()
	})

	it('показывает регионы WA и CE в списке поля «Регион»', async () => {
		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={client()} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		await userEvent.click(screen.getByRole('button', { name: 'Разблокировка' }))

		const label = await screen.findByText('Регион')
		const row = label.closest('.editor-field') as HTMLElement

		await userEvent.click(within(row).getByRole('combobox'))

		expect(await screen.findByText('Северная Америка')).toBeInTheDocument()
		expect(screen.getByText('Центральная Европа')).toBeInTheDocument()
	})

	it('открывает только одну верхнеуровневую группу', async () => {
		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={client()} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		await userEvent.click(screen.getByRole('button', { name: 'Разблокировка' }))

		expect(await screen.findByText('Цена')).toBeInTheDocument()

		await userEvent.click(screen.getByRole('button', { name: 'Дополнительно' }))

		await waitFor(() => expect(screen.queryByText('Цена')).not.toBeInTheDocument())
	})

	it('сбрасывает группу из контекстного меню', async () => {
		const setField = vi.fn(async () => ({
			docId: 'doc-1',
			revision: 1,
			selector: '/Truck/GameData',
			value: null,
			dirty: true
		}))
		const document = { ...client(), setField } as unknown as DocumentClient

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={document} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		await userEvent.click(screen.getByRole('button', { name: 'Разблокировка' }))
		fireEvent.contextMenu(screen.getByRole('button', { name: 'Разблокировка' }))
		fireEvent.click(await screen.findByText('Сбросить "Разблокировка"'))

		await waitFor(() => expect(setField).toHaveBeenCalledWith(
			'doc-1',
			expect.any(Number),
			expect.objectContaining({ name: 'Price' }),
			{ kind: 'null' }
		))
	})

	it('показывает отдельную таблицу прицепа', async () => {
		const document = { ...client(), readTruck: vi.fn(async () => trailer()) } as unknown as DocumentClient

		render(
			<AntApp>
				<EditorPage name="scout_trailer_flatbed_1" kind="trailer" client={document} onBack={() => {}} />
			</AntApp>
		)

		expect(await screen.findByText('Полезное содержимое')).toBeInTheDocument()
		expect(screen.queryByText('Управление')).not.toBeInTheDocument()

		await userEvent.click(screen.getByRole('button', { name: 'Полезное содержимое' }))

		expect(await screen.findByText('Объём воды')).toBeInTheDocument()
		expect(screen.getByText('Кол-во груза')).toBeInTheDocument()

		await userEvent.click(screen.getByRole('button', { name: 'Масса' }))

		expect(await screen.findByText('Масса прицепа')).toBeInTheDocument()
		expect(screen.getByText('Масса топлива')).toBeInTheDocument()
	})

	it('показывает ошибку открытия', async () => {
		const failing = { ...client(), open: vi.fn(async () => { throw new Error('файл не найден') }) } as unknown as DocumentClient

		render(
			<AntApp>
				<EditorPage name="missing" client={failing} onBack={() => {}} />
			</AntApp>
		)

		expect(await screen.findByText('Не удалось открыть файл')).toBeInTheDocument()
		expect(screen.getByText('файл не найден')).toBeInTheDocument()
	})
	it('снимает отметку несохранённых правок после сохранения', async () => {
		const setField = vi.fn(async () => ({
			docId: 'doc-1',
			revision: 1,
			selector: '/Truck/GameData',
			value: null,
			dirty: true
		}))
		const saveAll = vi.fn(async () => ([{
			docId: 'doc-1',
			path: 'ank_mk38.xml',
			bytes: 10,
			revision: 2
		}]))
		const document = { ...client(), setField, saveAll } as unknown as DocumentClient

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={document} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		await userEvent.click(screen.getByRole('button', { name: 'Разблокировка' }))
		fireEvent.contextMenu(screen.getByRole('button', { name: 'Разблокировка' }))
		fireEvent.click(await screen.findByText('Сбросить "Разблокировка"'))

		await waitFor(() => expect(setField).toHaveBeenCalled())
		expect(screen.getByLabelText('unsaved')).toBeInTheDocument()

		await userEvent.click(screen.getByRole('button', { name: 'save' }))

		await waitFor(() => expect(screen.queryByLabelText('unsaved')).not.toBeInTheDocument())
		expect(saveAll).toHaveBeenCalledWith(true)

		await waitSaveFinished()
	})

	it('показывает сборку архива во время сохранения', async () => {
		const setField = vi.fn(async () => ({
			docId: 'doc-1',
			revision: 1,
			selector: '/Truck/GameData',
			value: null,
			dirty: true
		}))
		let finish: (value: unknown[]) => void = () => {}
		const saveAll = vi.fn(() => new Promise<unknown[]>(resolve => {
			finish = resolve
			}))
		const document = { ...client(), setField, saveAll } as unknown as DocumentClient

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={document} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		await userEvent.click(screen.getByRole('button', { name: 'Разблокировка' }))
		fireEvent.contextMenu(screen.getByRole('button', { name: 'Разблокировка' }))
		fireEvent.click(await screen.findByText('Сбросить "Разблокировка"'))

		await waitFor(() => expect(setField).toHaveBeenCalled())
		await userEvent.click(screen.getByRole('button', { name: 'save' }))

		expect(await screen.findByText('Сборка архива…')).toBeInTheDocument()

		await act(async () => {
			finish([])
		})

		await waitFor(() => expect(screen.queryByText('Сборка архива…')).not.toBeInTheDocument())
	})

	it('экспортирует параметры в .epf', async () => {
		const exportEpf = vi.fn(async () => ({
			path: 'ank_mk38.epf',
			selectors: 1,
			attributes: 2,
			actions: 0,
			related: 0,
			addons: 0,
			missingRelated: 0,
			missingAddons: 0
		}))
		const document = { ...client(), exportEpf } as unknown as DocumentClient

		vi.mocked(save).mockResolvedValue('ank_mk38.epf')

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={document} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		await userEvent.click(screen.getByLabelText('editor-menu'))
		await userEvent.click(await screen.findByText('Экспорт параметров'))

		const dialog = await screen.findByRole('dialog')

		expect(within(dialog).getByText('Экспорт в .epf')).toBeInTheDocument()

		await userEvent.click(within(dialog).getByRole('button', { name: 'Экспортировать' }))

		await waitFor(() => expect(exportEpf).toHaveBeenCalledWith('doc-1', 'ank_mk38.epf', DEFAULT_SCOPE))
		expect(await screen.findByText('Экспортировано автомобилей: 1. Атрибутов: 2 (связанных: 0, аддонов: 0).'))
			.toBeInTheDocument()
	})

	it('передаёт снятые разделы состава при экспорте', async () => {
		const exportEpf = vi.fn(async () => ({
			path: 'ank_mk38.epf',
			selectors: 1,
			attributes: 2,
			actions: 0,
			related: 0,
			addons: 0,
			missingRelated: 0,
			missingAddons: 0
		}))
		const document = { ...client(), exportEpf } as unknown as DocumentClient

		vi.mocked(save).mockResolvedValue('ank_mk38.epf')

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={document} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		await userEvent.click(screen.getByLabelText('editor-menu'))
		await userEvent.click(await screen.findByText('Экспорт параметров'))

		const dialog = await screen.findByRole('dialog')

		await userEvent.click(within(dialog).getByRole('checkbox', { name: 'Действия' }))
		await userEvent.click(within(dialog).getByRole('button', { name: 'Экспортировать' }))

		await waitFor(() => expect(exportEpf).toHaveBeenCalledWith(
			'doc-1',
			'ank_mk38.epf',
			{ main: true, related: true, addons: true, actions: false }
		))
	})

	it('импортирует параметры из .epf без сохранения', async () => {
		const importEpf = vi.fn(async () => importReport({
			documents: [
				{ info: documentInfo({ revision: 5, dirty: true }), attributes: 2, actions: 1 }
			]
		}))
		const document = { ...client(), importEpf } as unknown as DocumentClient

		vi.mocked(open).mockResolvedValue('ank_mk38.epf')

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={document} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		await userEvent.click(screen.getByLabelText('editor-menu'))
		await userEvent.click(await screen.findByText('Импорт параметров'))

		const dialog = await screen.findByRole('dialog')

		expect(within(dialog).getByText('Импорт из .epf')).toBeInTheDocument()

		await userEvent.click(within(dialog).getByRole('button', { name: 'Импортировать' }))

		await waitFor(() => expect(importEpf).toHaveBeenCalledWith(
			'doc-1',
			'ank_mk38.epf',
			DEFAULT_SCOPE,
			false
		))
		expect(document.saveAll).not.toHaveBeenCalled()
		expect(await screen.findByLabelText('unsaved')).toBeInTheDocument()
		expect(await screen.findByText(
			'Импортировано автомобилей: 1. Атрибутов: 2 (связанных: 1, аддонов: 0), действий: 1.'
		)).toBeInTheDocument()
	})

	it('синхронизирует версии и скрытые документы после импорта', async () => {
		const importEpf = vi.fn(async () => importReport({
			documents: [
				{ info: documentInfo({ revision: 5, dirty: false }), attributes: 2, actions: 0 },
				{
					info: documentInfo({
						docId: 'doc-addon',
						kind: 'addon',
						name: 'addon',
						path: 'addon.xml',
						archiveName: 'addon.xml',
						revision: 3,
						dirty: true
					}),
					attributes: 1,
					actions: 0
				}
			]
		}))
		const setField = vi.fn(async () => ({
			docId: 'doc-1',
			revision: 6,
			selector: '/Truck/GameData',
			value: null,
			dirty: true
		}))
		const document = { ...client(), importEpf, setField } as unknown as DocumentClient

		vi.mocked(open).mockResolvedValue('ank_mk38.epf')

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={document} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		await userEvent.click(screen.getByLabelText('editor-menu'))
		await userEvent.click(await screen.findByText('Импорт параметров'))

		const dialog = await screen.findByRole('dialog')

		await userEvent.click(within(dialog).getByRole('button', { name: 'Импортировать' }))

		// Скрытый импортом аддон учитывается в dirty и сохранении.
		expect(await screen.findByLabelText('unsaved')).toBeInTheDocument()

		await userEvent.click(screen.getByRole('button', { name: 'save' }))

		await waitFor(() => expect(document.saveAll).toHaveBeenCalledWith(true))
		await waitFor(() => expect(document.close).toHaveBeenCalledWith('doc-addon', true))

		await waitSaveFinished()

		// Версия показанного документа обновлена: правка идёт с revision импорта.
		await userEvent.click(await screen.findByRole('button', { name: 'Разблокировка' }))
		fireEvent.contextMenu(screen.getByRole('button', { name: 'Разблокировка' }))
		fireEvent.click(await screen.findByText('Сбросить "Разблокировка"'))

		await waitFor(() => expect(setField).toHaveBeenCalled())
		// Первая правка после импорта использует версию из отчёта, а не старую.
		const first = setField.mock.calls[0] as unknown as [string, number]

		expect(first[0]).toBe('doc-1')
		expect(first[1]).toBe(5)
	})

	it('сбрасывает документ и показывает число полей', async () => {
		const resetDefaults = vi.fn(async () => defaultsReport({ changed: 3 }))
		const saveAll = vi.fn(async () => [])
		const document = { ...client(), resetDefaults, saveAll } as unknown as DocumentClient

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={document} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		await userEvent.click(screen.getByLabelText('editor-menu'))
		await userEvent.click(await screen.findByText('Сбросить'))

		const dialog = await screen.findByRole('dialog')

		await userEvent.click(dialog.querySelector('.ant-btn-primary') as HTMLElement)

		await waitFor(() => expect(resetDefaults).toHaveBeenCalledWith('doc-1'))
		expect(saveAll).not.toHaveBeenCalled()
		expect(await screen.findByText('Сброшено полей: 3. Не забудьте сохранить изменения')).toBeInTheDocument()
	})

	it('предупреждает, что параметры уже совпадают', async () => {
		const resetDefaults = vi.fn(async () => defaultsReport({ changed: 0 }))
		const document = { ...client(), resetDefaults } as unknown as DocumentClient

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={document} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		await userEvent.click(screen.getByLabelText('editor-menu'))
		await userEvent.click(await screen.findByText('Сбросить'))

		const dialog = await screen.findByRole('dialog')

		await userEvent.click(dialog.querySelector('.ant-btn-primary') as HTMLElement)

		expect(await screen.findByText('Параметры уже соответствуют значениям игры')).toBeInTheDocument()
	})

	it('предупреждает, что значений по умолчанию нет', async () => {
		const resetDefaults = vi.fn(async () => defaultsReport({ changed: 0, total: 0, authoritative: false }))
		const document = { ...client(), resetDefaults } as unknown as DocumentClient

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={document} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		await userEvent.click(screen.getByLabelText('editor-menu'))
		await userEvent.click(await screen.findByText('Сбросить'))

		const dialog = await screen.findByRole('dialog')

		await userEvent.click(dialog.querySelector('.ant-btn-primary') as HTMLElement)

		expect(await screen.findByText('Для этих документов нет значений по умолчанию')).toBeInTheDocument()
	})

	it('перечитывает модель после правки поля и показывает значение после раскрытия группы', async () => {
		let model = truck(1000)
		const readTruck = vi.fn(async () => model)
		const setField = vi.fn(async () => {
			model = truck(2000)

			return {
				docId: 'doc-1',
				revision: 1,
				selector: '/Truck/GameData',
				value: null,
				dirty: true
			}
		})
		const document = { ...client(), readTruck, setField } as unknown as DocumentClient

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={document} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		await userEvent.click(screen.getByRole('button', { name: 'Разблокировка' }))

		const input = await screen.findByDisplayValue('1000')

		fireEvent.change(input, { target: { value: '2000' } })
		fireEvent.blur(input)

		await waitFor(() => expect(setField).toHaveBeenCalled())
		await waitFor(() => expect(readTruck).toHaveBeenCalledTimes(2))
		expect(await screen.findByDisplayValue('2000')).toBeInTheDocument()

		await userEvent.click(screen.getByRole('button', { name: 'Разблокировка' }))
		await waitFor(() => expect(screen.queryByText('Цена')).not.toBeInTheDocument())
		await userEvent.click(screen.getByRole('button', { name: 'Разблокировка' }))

		expect(await screen.findByDisplayValue('2000')).toBeInTheDocument()
	})

	it('возвращает прежнее значение, если запись не удалась', async () => {
		const readTruck = vi.fn(async () => truck())
		const setField = vi.fn(async () => {
			throw new Error('запись запрещена')
		})
		const document = { ...client(), readTruck, setField } as unknown as DocumentClient

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={document} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		await userEvent.click(screen.getByRole('button', { name: 'Разблокировка' }))

		const input = await screen.findByDisplayValue('1000')

		fireEvent.change(input, { target: { value: '2000' } })
		fireEvent.blur(input)

		await waitFor(() => expect(setField).toHaveBeenCalled())
		expect(await screen.findByText('запись запрещена')).toBeInTheDocument()
		await waitFor(() => expect(screen.getByDisplayValue('1000')).toBeInTheDocument())
		expect(readTruck).toHaveBeenCalledTimes(1)
	})

	it('перечитывает связанные модели после сброса', async () => {
		const resetDefaults = vi.fn(async () => defaultsReport())
		const readTruck = vi.fn(async () => truckWithEngines())
		const readEngines = vi.fn(async () => [])
		const open = vi.fn(async (kind: string) => kind === 'engines'
			? {
				docId: 'doc-engine',
				kind: 'engines' as const,
				name: 'engines_file',
				path: 'engines_file.xml',
				archiveName: 'engines_file.xml',
				dlc: null,
				modName: null,
				revision: 0,
				dirty: false
			}
			: {
				docId: 'doc-1',
				kind: 'truck' as const,
				name: 'ank_mk38',
				path: 'ank_mk38.xml',
				archiveName: 'ank_mk38.xml',
				dlc: null,
				modName: null,
				revision: 0,
				dirty: false
			})
		const document = { ...client(), open, readTruck, readEngines, resetDefaults } as unknown as DocumentClient

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={document} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		await userEvent.click(screen.getByLabelText('editor-menu'))
		await userEvent.click(await screen.findByText('Сбросить'))

		const dialog = await screen.findByRole('dialog')

		await userEvent.click(dialog.querySelector('.ant-btn-primary') as HTMLElement)

		await waitFor(() => expect(readTruck).toHaveBeenCalledTimes(2))
		await waitFor(() => expect(readEngines).toHaveBeenCalledTimes(2))
	})

	it('оставляет окно сохранения не меньше 500 мс', async () => {
		const setField = vi.fn(async () => ({
			docId: 'doc-1',
			revision: 1,
			selector: '/Truck/GameData',
			value: null,
			dirty: true
		}))
		const saveAll = vi.fn(async () => [])
		const document = { ...client(), setField, saveAll } as unknown as DocumentClient

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={document} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		await userEvent.click(screen.getByRole('button', { name: 'Разблокировка' }))

		const input = await screen.findByDisplayValue('1000')

		fireEvent.change(input, { target: { value: '2000' } })
		fireEvent.blur(input)
		await waitFor(() => expect(setField).toHaveBeenCalled())

		const started = Date.now()

		await userEvent.click(screen.getByRole('button', { name: 'save' }))

		expect(screen.getByText('Сборка архива…')).toBeInTheDocument()

		await waitFor(
			() => expect(screen.queryByText('Сборка архива…')).not.toBeInTheDocument(),
			{ timeout: 3000 }
		)
		expect(Date.now() - started).toBeGreaterThanOrEqual(500)
	})

	it('снимает метку изменённого файла сразу после полного сброса', async () => {
		const resetDefaults = vi.fn(async () => defaultsReport({ changed: 3 }))
		const document = { ...client(), resetDefaults } as unknown as DocumentClient

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={document} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		await userEvent.click(screen.getByLabelText('editor-menu'))
		await userEvent.click(await screen.findByText('Сбросить'))

		const dialog = await screen.findByRole('dialog')

		await userEvent.click(dialog.querySelector('.ant-btn-primary') as HTMLElement)

		await waitFor(() => expect(mocks.unmarkEdited).toHaveBeenCalledWith('ank_mk38'))
		expect(resetDefaults).toHaveBeenCalledWith('doc-1')
	})

	it('не снимает метку изменённого файла при частичном сбросе', async () => {
		const resetDefaults = vi.fn(async () => defaultsReport({ changed: 3 }))
		const document = { ...client(), resetDefaults } as unknown as DocumentClient

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={document} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		await userEvent.click(screen.getByLabelText('editor-menu'))
		await userEvent.click(await screen.findByText('Сбросить'))

		const dialog = await screen.findByRole('dialog')

		await userEvent.click(screen.getByRole('checkbox', { name: /Краны, прицепы/ }))
		await userEvent.click(dialog.querySelector('.ant-btn-primary') as HTMLElement)

		await waitFor(() => expect(resetDefaults).toHaveBeenCalledWith('doc-1'))
		expect(mocks.unmarkEdited).not.toHaveBeenCalled()
	})

	it('снимает метку повторно после сохранения без правок', async () => {
		const resetDefaults = vi.fn(async () => defaultsReport({ changed: 2, revision: 3 }))
		const saveAll = vi.fn(async () => ([{
			docId: 'doc-1',
			path: 'ank_mk38.xml',
			bytes: 10,
			revision: 3
		}]))
		const document = { ...client(), resetDefaults, saveAll } as unknown as DocumentClient

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={document} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		await userEvent.click(screen.getByLabelText('editor-menu'))
		await userEvent.click(await screen.findByText('Сбросить'))
		await userEvent.click((await screen.findByRole('dialog')).querySelector('.ant-btn-primary') as HTMLElement)

		await waitFor(() => expect(mocks.unmarkEdited).toHaveBeenCalledTimes(1))

		await userEvent.click(screen.getByRole('button', { name: 'save' }))

		await waitFor(() => expect(mocks.unmarkEdited).toHaveBeenCalledTimes(2))
		expect(mocks.unmarkEdited).toHaveBeenLastCalledWith('ank_mk38')

		await waitSaveFinished()
	})

	it('не снимает метку повторно, если документ правили после сброса', async () => {
		const resetDefaults = vi.fn(async () => defaultsReport({ changed: 2, revision: 2 }))
		const setField = vi.fn(async () => ({
			docId: 'doc-1',
			revision: 3,
			selector: '/Truck/GameData',
			value: null,
			dirty: true
		}))
		const saveAll = vi.fn(async () => ([{
			docId: 'doc-1',
			path: 'ank_mk38.xml',
			bytes: 10,
			revision: 3
		}]))
		const document = { ...client(), resetDefaults, setField, saveAll } as unknown as DocumentClient

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={document} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		await userEvent.click(screen.getByLabelText('editor-menu'))
		await userEvent.click(await screen.findByText('Сбросить'))
		await userEvent.click((await screen.findByRole('dialog')).querySelector('.ant-btn-primary') as HTMLElement)

		await waitFor(() => expect(mocks.unmarkEdited).toHaveBeenCalledTimes(1))

		await userEvent.click(screen.getByRole('button', { name: 'Разблокировка' }))

		const input = await screen.findByDisplayValue('1000')

		fireEvent.change(input, { target: { value: '2000' } })
		fireEvent.blur(input)
		await waitFor(() => expect(setField).toHaveBeenCalled())

		await userEvent.click(screen.getByRole('button', { name: 'save' }))

		await waitFor(() => expect(saveAll).toHaveBeenCalled())
		expect(mocks.unmarkEdited).toHaveBeenCalledTimes(1)

		await waitSaveFinished()
	})

	it('ошибка снятия метки не отменяет сброс', async () => {
		const resetDefaults = vi.fn(async () => defaultsReport({ changed: 3 }))

		mocks.unmarkEdited.mockRejectedValueOnce(new Error('нет доступа'))

		const document = { ...client(), resetDefaults } as unknown as DocumentClient

		render(
			<AntApp>
				<EditorPage name="ank_mk38" client={document} onBack={() => {}} />
			</AntApp>
		)

		await screen.findByText('Разблокировка')
		await userEvent.click(screen.getByLabelText('editor-menu'))
		await userEvent.click(await screen.findByText('Сбросить'))

		const dialog = await screen.findByRole('dialog')

		await userEvent.click(dialog.querySelector('.ant-btn-primary') as HTMLElement)

		expect(await screen.findByText('Не удалось снять метку «изменён»: нет доступа')).toBeInTheDocument()
		expect(resetDefaults).toHaveBeenCalledWith('doc-1')
		expect(await screen.findByText('Сброшено полей: 3. Не забудьте сохранить изменения')).toBeInTheDocument()
	})
})
