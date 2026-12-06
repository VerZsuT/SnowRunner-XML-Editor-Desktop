import type {
	EpfExportManyReport,
	EpfImportManyReport,
	EpfScanEntry,
	EpfScanFile,
	EpfScanReport,
	EpfScope,
	VehicleFile
} from '@/api/bindings'
import type { EpfTransferClient } from '@/api/epf'
import type { VehicleCategory } from '@/api/vehicles'
import { registerConfig } from '@/config'
import { ListsPage } from '@/pages/lists'
import { EpfTransferModal } from '@/pages/lists/components/epf-transfer'
import type { TransferCategory, TransferFilters, TransferRow } from '@/pages/lists/epf-transfer'
import { buildImportRows, filterTransferRows } from '@/pages/lists/epf-transfer'
import type { VehicleSource } from '@/pages/lists/utilities'
import { filterVehicles, matchesVehicleSearch } from '@/pages/lists/utilities'
import { Lang, LOCALES } from '@/utilities/localization'
import { formatString } from '@/utilities/strings'
import { open, save } from '@tauri-apps/plugin-dialog'
import { App as AntApp } from 'antd'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { useState } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('@tauri-apps/plugin-dialog', () => ({
	open: vi.fn(),
	save: vi.fn()
}))

/** Тексты интерфейса: тесты сверяют подписи, не дублируя строки локали. */
const UI = LOCALES[Lang.ru]

/** Состав данных `.epf` по умолчанию: все разделы включены. */
const DEFAULT_SCOPE: EpfScope = { main: true, related: true, addons: true, actions: true }

/** Ключи строк модалки: имя, признак прицепа, DLC и мод. */
const ANK = 'ank_mk38|false||'
const KENWORTH = 'kenworth_963|false||'
const ZIKZ = 'zikz_5368|false||'
const TRAILER = 'trailer_a|true||'

/** Пути файлов `.epf` в подставных диалогах. */
const FIRST_PATH = 'D:/epf/first.epf'
const OLD_PATH = 'D:/epf/old.epf'
const NEW_PATH = 'D:/epf/new.epf'
const SAVE_PATH = 'D:/epf/SnowRunner.epf'

/** Файл автомобиля в архиве. */
function file(
	name: string,
	options: {
		truckType?: string
		dlc?: string
		modName?: string
		uiName?: string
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
		uiIcon: null
	}
}

/** Запись автомобиля в файле `.epf`. */
function entry(name: string, overrides: Partial<EpfScanEntry> = {}): EpfScanEntry {
	return {
		name,
		isTrailer: false,
		dlc: null,
		modName: null,
		exportedAt: '2026-12-06T12:00:00Z',
		selectors: 1,
		attributes: 1,
		actions: 0,
		related: 0,
		addons: 0,
		...overrides
	}
}

/** Прочитанный файл `.epf` с записями. */
function scanned(name: string, entries: EpfScanEntry[]): EpfScanFile {
	return {
		path: `D:/epf/${name}`,
		name,
		version: '4.0',
		error: null,
		entries
	}
}

/** Отчёт пакетного импорта `.epf`. */
function importReport(overrides: Partial<EpfImportManyReport> = {}): EpfImportManyReport {
	return {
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
		errors: [],
		...overrides
	}
}

/** Отчёт пакетного экспорта `.epf`. */
function exportReport(overrides: Partial<EpfExportManyReport> = {}): EpfExportManyReport {
	return {
		path: SAVE_PATH,
		exported: 1,
		selectors: 1,
		attributes: 3,
		actions: 0,
		related: 0,
		addons: 0,
		missingRelated: 0,
		missingAddons: 0,
		cancelled: false,
		errors: [],
		...overrides
	}
}

/** Клиент массового обмена `.epf` с подставными ответами. */
function transferClient(overrides: Partial<EpfTransferClient> = {}): EpfTransferClient {
	return {
		scan: vi.fn(async () => ({ files: [] })),
		importMany: vi.fn(async () => importReport()),
		exportMany: vi.fn(async () => exportReport()),
		...overrides
	}
}

/** Клиент сканирования, который находит записи в одном файле. */
function scanning(report: EpfScanReport): EpfTransferClient {
	return transferClient({ scan: vi.fn(async () => report) })
}

/** Параметры обвязки модалки. */
interface HarnessProps {
	/** Клиент команд `.epf`. */
	client: EpfTransferClient

	/** Загрузчик файлов категории. */
	load(category: VehicleCategory): Promise<VehicleFile[]>

	/** Начальная категория модалки. */
	category?: VehicleCategory

	/** Импорт записан. */
	onImported?(categories: TransferCategory[]): void

	/** Модалка закрыта. */
	onClose?(): void
}

/**
 * Обвязка модалки: сессия списка открывает её и закрывает по `onClose`.
 * Вложенное состояние повторяет реальное поведение `ListsPage`.
 */
function TransferHarness({
	client,
	load,
	category = 'trucks',
	onImported,
	onClose
}: HarnessProps) {
	const [opened, setOpened] = useState(true)

	return (
		<AntApp>
			<span data-transfer-opened={String(opened)} hidden />
			<EpfTransferModal
				open={opened}
				category={category}
				load={load}
				gameTexts={null}
				texts={UI.lists}
				epf={UI.epf}
				operations={UI.operations}
				client={client}
				onClose={() => {
					setOpened(false)
					onClose?.()
				}}
				onImported={categories => onImported?.(categories)}
				onArchiveChanged={() => {}}
			/>
		</AntApp>
	)
}

/** Параметры рендера модалки без списка. */
interface RenderOptions {
	/** Клиент команд `.epf`. */
	client: EpfTransferClient

	/** Файлы архива по категориям. */
	files?: Partial<Record<TransferCategory, VehicleFile[]>>

	/** Импорт записан. */
	onImported?(categories: TransferCategory[]): void

	/** Модалка закрыта. */
	onClose?(): void
}

/** Рисует модалку с подставными файлами и клиентом. */
function renderTransfer({ client, files = {}, onImported, onClose }: RenderOptions) {
	return render(
		<TransferHarness
			client={client}
			load={async category => files[category] ?? []}
			onImported={onImported}
			onClose={onClose}
		/>
	)
}

/** Строка модалки по ключу записи: модалка рендерится в portal, вне контейнера. */
function transferRow(key: string): HTMLElement {
	const element = document.querySelector<HTMLElement>(`[data-transfer-key="${key}"]`)

	if (!element) {
		throw new Error(`Строка ${key} не найдена`)
	}

	return element
}

/** Состояние модалки в обвязке: открыта ли она после операции. */
function transferOpened(): string | null {
	return document.querySelector('[data-transfer-opened]')
		?.getAttribute('data-transfer-opened') ?? null
}

/** Текст счётчика выбранных строк. */
function selectedText(count: number): string {
	return formatString(UI.epf.selected, String(count))
}

/** Нажимает «Импорт»: диалог возвращает пути, сканирование — заданный отчёт. */
async function startImport(paths: string[] = [FIRST_PATH]): Promise<void> {
	vi.mocked(open).mockResolvedValue(paths)
	await userEvent.click(screen.getByText(UI.epf.import))
	await screen.findByText(UI.epf.importTitle)
}

/** Нажимает «Экспорт» и ждёт список файлов текущей категории. */
async function startExport(): Promise<void> {
	await userEvent.click(screen.getByText(UI.epf.export))
	await screen.findByText(UI.epf.exportTitle)
}

describe('модалка массового обмена', () => {
	beforeEach(() => {
		registerConfig()
		vi.mocked(open).mockReset()
		vi.mocked(save).mockReset()
	})

	it('открывает модалку с двумя действиями кнопкой списка', async () => {
		render(
			<AntApp>
				<ListsPage
					load={async () => [file('ank_mk38')]}
					lists={async () => ({ favorites: [], edited: [] })}
					transfer={transferClient()}
					onOpen={() => {}}
				/>
			</AntApp>
		)

		await userEvent.click(await screen.findByLabelText('transfer'))

		expect(await screen.findByText(UI.epf.title)).toBeInTheDocument()

		const dialog = await screen.findByRole('dialog')

		expect(within(dialog).getByText(UI.epf.importHint)).toBeInTheDocument()
		expect(within(dialog).getByText(UI.epf.exportHint)).toBeInTheDocument()
		expect(within(dialog).getByText(UI.epf.import)).toBeInTheDocument()
		expect(within(dialog).getByText(UI.epf.export)).toBeInTheDocument()
		expect(dialog.querySelectorAll('.epf-transfer-action')).toHaveLength(2)
	})

	it('показывает дату, счётчики и недоступную запись при импорте', async () => {
		const client = scanning({
			files: [
				scanned('old.epf', [
					entry('ank_mk38', {
						attributes: 5,
						related: 1,
						exportedAt: '2026-01-01T00:00:00Z'
					}),
					entry('zikz_5368', { attributes: 2, exportedAt: null })
				]),
				scanned('new.epf', [entry('ank_mk38', { attributes: 12, related: 3, addons: 2 })])
			]
		})

		renderTransfer({ client, files: { trucks: [file('ank_mk38')] } })

		await startImport([OLD_PATH, NEW_PATH])

		// Импорт выбирает несколько файлов сразу.
		expect(vi.mocked(open)).toHaveBeenCalledWith(expect.objectContaining({
			multiple: true,
			directory: false
		}))

		await screen.findByText('ANK MK38')

		const ank = transferRow(ANK)

		// Свежий файл — первый источник: у строки видны счётчики и дата экспорта.
		expect(within(ank).getByText('new.epf')).toBeInTheDocument()
		expect(within(ank).getByText('12 атр., 3 связ., 2 адд.')).toBeInTheDocument()
		expect(ank.querySelector('.epf-transfer-source-date')).toHaveTextContent(/^экспорт: .+/)

		// Запись без файла в архиве выключена и не выбирается.
		const zikz = transferRow(ZIKZ)

		expect(zikz).toHaveAttribute('aria-disabled', 'true')
		expect(within(zikz).getByText(UI.epf.missing)).toBeInTheDocument()

		await userEvent.click(zikz)

		expect(screen.getByText(selectedText(0))).toBeInTheDocument()
	})

	it('позволяет выбрать, из какого файла брать значения автомобиля', async () => {
		const importMany = vi.fn(async () => importReport())
		const client = transferClient({
			scan: vi.fn(async () => ({
				files: [
					scanned('old.epf', [
						entry('ank_mk38', {
							attributes: 5,
							related: 1,
							exportedAt: '2026-01-01T00:00:00Z'
						})
					]),
					scanned('new.epf', [entry('ank_mk38', { attributes: 12, related: 3, addons: 2 })])
				]
			})),
			importMany
		})

		renderTransfer({ client, files: { trucks: [file('ank_mk38')] } })

		await startImport([OLD_PATH, NEW_PATH])

		await screen.findByText('ANK MK38')

		// Автомобиль есть в двух файлах: у строки выбор источника.
		await userEvent.click(within(transferRow(ANK)).getByText('new.epf'))
		await userEvent.click(await screen.findByText('old.epf'))

		const ank = transferRow(ANK)

		await waitFor(() => expect(within(ank).getByText('5 атр., 1 связ., 0 адд.')).toBeInTheDocument())

		await userEvent.click(ank)
		await userEvent.click(screen.getByRole('button', { name: UI.epf.importAction }))

		await waitFor(() => expect(importMany).toHaveBeenCalledWith(
			[{ path: OLD_PATH, name: 'ank_mk38', kind: 'truck', modName: null }],
			DEFAULT_SCOPE
		))
	})

	it('выбирает все видимые доступные строки, не трогая недоступные', async () => {
		const client = scanning({
			files: [
				scanned('all.epf', [
					entry('ank_mk38'),
					entry('kenworth_963'),
					entry('zikz_5368')
				])
			]
		})

		renderTransfer({
			client,
			files: {
				trucks: [
					file('ank_mk38', { truckType: 'OFFROAD' }),
					file('kenworth_963', { truckType: 'HEAVY' })
				]
			}
		})

		await startImport()

		await screen.findByText('KENWORTH 963')

		await userEvent.click(screen.getByText(UI.epf.selectAll))

		expect(screen.getByText(selectedText(2))).toBeInTheDocument()
		expect(transferRow(ANK)).toHaveAttribute('aria-checked', 'true')
		expect(transferRow(KENWORTH)).toHaveAttribute('aria-checked', 'true')
		expect(transferRow(ZIKZ)).toHaveAttribute('aria-checked', 'false')
		expect(screen.getByText(UI.epf.clearAll)).toBeInTheDocument()

		await userEvent.click(screen.getByText(UI.epf.clearAll))

		expect(screen.getByText(selectedText(0))).toBeInTheDocument()

		// Поиск сужает видимые строки: «Выбрать все» берёт только их.
		await userEvent.type(screen.getByPlaceholderText(UI.lists.search), 'ken')
		await waitFor(() => expect(screen.queryByText('ANK MK38')).not.toBeInTheDocument())
		await userEvent.click(screen.getByText(UI.epf.selectAll))

		expect(screen.getByText(selectedText(1))).toBeInTheDocument()
		expect(transferRow(KENWORTH)).toHaveAttribute('aria-checked', 'true')
		expect(document.querySelector(`[data-transfer-key="${ANK}"]`)).toBeNull()
	})

	it('держит фильтры и поиск модалки отдельно от основного списка', async () => {
		const load = vi.fn(async (category: VehicleCategory) => (
			category === 'trucks'
				? [
					file('ank_mk38', { truckType: 'OFFROAD' }),
					file('kenworth_963', { truckType: 'HEAVY' })
				]
				: []
		))
		const client = scanning({
			files: [scanned('all.epf', [entry('ank_mk38'), entry('kenworth_963')])]
		})

		const { container } = render(
			<AntApp>
				<ListsPage
					load={load}
					lists={async () => ({ favorites: [], edited: [] })}
					transfer={client}
					onOpen={() => {}}
				/>
			</AntApp>
		)

		expect(await screen.findByText('ANK MK38')).toBeInTheDocument()

		// Поиск основного списка оставляет только ANK.
		await userEvent.type(screen.getByPlaceholderText(UI.lists.search), 'ank')

		const page = container.querySelector('.lists') as HTMLElement

		expect(page.querySelector('[data-vehicle="kenworth_963"]')).toBeNull()
		expect(page.querySelector('[data-vehicle="ank_mk38"]')).not.toBeNull()

		vi.mocked(open).mockResolvedValue([FIRST_PATH])
		await userEvent.click(screen.getByLabelText('transfer'))
		await userEvent.click(within(await screen.findByRole('dialog')).getByText(UI.epf.import))

		const dialog = await screen.findByRole('dialog')

		// Модалка показывает обе записи: поиск основного списка на неё не влияет.
		expect(await within(dialog).findByText('KENWORTH 963')).toBeInTheDocument()
		expect(within(dialog).getByText('ANK MK38')).toBeInTheDocument()

		await userEvent.type(within(dialog).getByPlaceholderText(UI.lists.search), 'ken')

		// Поиск модалки оставляет только KENWORTH: подсветка дробит название, сверяем строки.
		expect(document.querySelector(`[data-transfer-key="${ANK}"]`)).toBeNull()
		expect(transferRow(KENWORTH)).toBeInTheDocument()

		// Основной список по-прежнему отфильтрован своим поиском.
		expect(page.querySelector('[data-vehicle="ank_mk38"]')).not.toBeNull()
		expect(page.querySelector('[data-vehicle="kenworth_963"]')).toBeNull()

		await userEvent.click(within(dialog).getByRole('button', { name: UI.epf.cancel }))

		expect(page.querySelector('[data-vehicle="ank_mk38"]')).not.toBeNull()
		expect(page.querySelector('[data-vehicle="kenworth_963"]')).toBeNull()
	})

	it('передаёт в команду снятые разделы состава', async () => {
		const importMany = vi.fn(async () => importReport())
		const client = transferClient({
			scan: vi.fn(async () => ({ files: [scanned('first.epf', [entry('ank_mk38')])] })),
			importMany
		})

		renderTransfer({ client, files: { trucks: [file('ank_mk38')] } })

		await startImport()

		await screen.findByText('ANK MK38')

		await userEvent.click(transferRow(ANK))
		await userEvent.click(screen.getByText(UI.epf.related))
		await userEvent.click(screen.getByText(UI.epf.addons))
		await userEvent.click(screen.getByRole('button', { name: UI.epf.importAction }))

		await waitFor(() => expect(importMany).toHaveBeenCalledWith(
			[{ path: FIRST_PATH, name: 'ank_mk38', kind: 'truck', modName: null }],
			{ main: true, related: false, addons: false, actions: true }
		))
	})

	it('выключает импорт, когда сняты все разделы состава', async () => {
		const importMany = vi.fn(async () => importReport())
		const client = transferClient({
			scan: vi.fn(async () => ({ files: [scanned('first.epf', [entry('ank_mk38')])] })),
			importMany
		})

		renderTransfer({ client, files: { trucks: [file('ank_mk38')] } })

		await startImport()

		await screen.findByText('ANK MK38')

		await userEvent.click(transferRow(ANK))

		for (const label of [UI.epf.main, UI.epf.related, UI.epf.addons, UI.epf.actions]) {
			await userEvent.click(screen.getByText(label))
		}

		expect(screen.getByRole('button', { name: UI.epf.importAction })).toBeDisabled()
		expect(screen.getByText(UI.epf.needChoice)).toBeInTheDocument()
		expect(importMany).not.toHaveBeenCalled()
	})

	it('закрывает модалку и сообщает об успехе, бэкапе и конфликте', async () => {
		const backup = 'initial_2026-12-06_12-00-00.pak'
		const importMany = vi.fn(async () => importReport({
			imported: 2,
			attributes: 8,
			related: 2,
			addons: 1,
			actions: 3,
			overridden: 1,
			backup
		}))
		const client = transferClient({
			scan: vi.fn(async () => ({ files: [scanned('first.epf', [entry('ank_mk38')])] })),
			importMany
		})
		const onImported = vi.fn()
		const onClose = vi.fn()

		renderTransfer({ client, files: { trucks: [file('ank_mk38')] }, onImported, onClose })

		await startImport()

		await screen.findByText('ANK MK38')

		await userEvent.click(transferRow(ANK))
		await userEvent.click(screen.getByRole('button', { name: UI.epf.importAction }))

		expect(await screen.findByText(
			formatString(UI.epf.imported, '2', '8', '2', '1', '3')
		)).toBeInTheDocument()
		expect(screen.getByText(formatString(UI.epf.backup, backup))).toBeInTheDocument()
		expect(screen.getByText(formatString(UI.epf.overridden, '1'))).toBeInTheDocument()

		expect(onImported).toHaveBeenCalledWith(['trucks'])
		expect(onClose).toHaveBeenCalledTimes(1)

		await waitFor(() => expect(transferOpened()).toBe('false'))
	})

	it('остаётся открытой при отмене импорта', async () => {
		const importMany = vi.fn(async () => importReport({ imported: 0, cancelled: true }))
		const client = transferClient({
			scan: vi.fn(async () => ({ files: [scanned('first.epf', [entry('ank_mk38')])] })),
			importMany
		})
		const onImported = vi.fn()
		const onClose = vi.fn()

		renderTransfer({ client, files: { trucks: [file('ank_mk38')] }, onImported, onClose })

		await startImport()

		await screen.findByText('ANK MK38')

		await userEvent.click(transferRow(ANK))
		await userEvent.click(screen.getByRole('button', { name: UI.epf.importAction }))

		expect(await screen.findByText(UI.operations.cancelled)).toBeInTheDocument()
		expect(onImported).not.toHaveBeenCalled()
		expect(onClose).not.toHaveBeenCalled()
		expect(transferOpened()).toBe('true')
		expect(screen.getByText(UI.epf.importTitle)).toBeInTheDocument()
	})

	it('экспортирует выбранные автомобили в один файл', async () => {
		const exportMany = vi.fn(async () => exportReport({
			exported: 2,
			attributes: 5,
			related: 1,
			addons: 1
		}))
		const client = transferClient({ exportMany })
		const onClose = vi.fn()

		renderTransfer({
			client,
			files: { trucks: [file('ank_mk38'), file('kenworth_963')] },
			onClose
		})

		await startExport()

		await screen.findByText('ANK MK38')

		await userEvent.click(transferRow(ANK))
		await userEvent.click(transferRow(KENWORTH))

		vi.mocked(save).mockResolvedValue(SAVE_PATH)

		await userEvent.click(screen.getByRole('button', { name: UI.epf.exportAction }))

		await waitFor(() => expect(exportMany).toHaveBeenCalledWith(
			[
				{ name: 'ank_mk38', kind: 'truck', modName: null },
				{ name: 'kenworth_963', kind: 'truck', modName: null }
			],
			SAVE_PATH,
			DEFAULT_SCOPE
		))
		expect(vi.mocked(save)).toHaveBeenCalledWith({
			defaultPath: 'SnowRunner.epf',
			filters: [{ name: 'EPF', extensions: ['epf'] }]
		})
		expect(await screen.findByText(
			formatString(UI.epf.exported, '2', '5', '1', '1')
		)).toBeInTheDocument()

		expect(onClose).toHaveBeenCalledTimes(1)

		await waitFor(() => expect(transferOpened()).toBe('false'))
	})

	it('показывает ошибки, обрабатывая остальные автомобили', async () => {
		const importMany = vi.fn(async () => importReport({
			imported: 1,
			attributes: 4,
			related: 1,
			missingRelated: 1,
			errors: [{ name: 'kenworth_963', message: 'Не удалось прочитать файл' }]
		}))
		const client = transferClient({
			scan: vi.fn(async () => ({
				files: [scanned('first.epf', [entry('ank_mk38'), entry('kenworth_963')])]
			})),
			importMany
		})
		const onImported = vi.fn()

		renderTransfer({
			client,
			files: { trucks: [file('ank_mk38'), file('kenworth_963')] },
			onImported
		})

		await startImport()

		await screen.findByText('KENWORTH 963')

		await userEvent.click(screen.getByText(UI.epf.selectAll))
		await userEvent.click(screen.getByRole('button', { name: UI.epf.importAction }))

		await waitFor(() => expect(importMany).toHaveBeenCalledTimes(1))
		expect(importMany).toHaveBeenCalledWith(
			[
				{ path: FIRST_PATH, name: 'ank_mk38', kind: 'truck', modName: null },
				{ path: FIRST_PATH, name: 'kenworth_963', kind: 'truck', modName: null }
			],
			DEFAULT_SCOPE
		)

		// Ошибка одной записи не отменяет остальные: есть сообщение об успехе.
		expect(await screen.findByText(UI.epf.failures)).toBeInTheDocument()
		expect(screen.getByText('kenworth_963: Не удалось прочитать файл')).toBeInTheDocument()
		expect(screen.getByText(formatString(UI.epf.missingRelated, '1'))).toBeInTheDocument()
		expect(await screen.findByText(
			formatString(UI.epf.imported, '1', '4', '1', '0', '0')
		)).toBeInTheDocument()

		expect(onImported).toHaveBeenCalledWith(['trucks'])

		// Модалка остаётся открытой: проблемные строки можно снять и повторить.
		expect(screen.getByText(UI.epf.importTitle)).toBeInTheDocument()
	})

	it('грузит только открытую вкладку и догружает вторую при переключении', async () => {
		const load = vi.fn(async (category: VehicleCategory) => (
			category === 'trucks' ? [file('ank_mk38')] : [file('trailer_a')]
		))

		render(<TransferHarness client={transferClient()} load={load} />)

		await startExport()

		await screen.findByText('ANK MK38')

		// При открытии списка загружена только текущая категория.
		expect(load).toHaveBeenCalledTimes(1)
		expect(load).toHaveBeenCalledWith('trucks')

		// У незагруженной вкладки счётчика нет: число строк ещё неизвестно.
		expect(screen.getByText(UI.lists.trailersCategory)).toBeInTheDocument()
		expect(screen.queryByText(`${UI.lists.trailersCategory} (0)`)).toBeNull()

		const tabs = within(screen.getByRole('radiogroup')).getAllByRole('radio')

		// Клик по скрытому input вкладки: у antd Segmented он без pointer-events.
		fireEvent.click(tabs[1])

		expect(await screen.findByText('TRAILER A')).toBeInTheDocument()
		expect(load).toHaveBeenCalledTimes(2)
		expect(load).toHaveBeenLastCalledWith('trailers')

		// После загрузки обеих категорий счётчики верны.
		expect(screen.getByText(`${UI.lists.trucksCategory} (1)`)).toBeInTheDocument()
		expect(screen.getByText(`${UI.lists.trailersCategory} (1)`)).toBeInTheDocument()

		// Возврат на первую вкладку берёт уже загруженный список.
		fireEvent.click(within(screen.getByRole('radiogroup')).getAllByRole('radio')[0])

		expect(await screen.findByText('ANK MK38')).toBeInTheDocument()
		expect(load).toHaveBeenCalledTimes(2)
	})

	it('снимает загрузку, когда список пришёл раньше очистки эффекта', async () => {
		// В сборке обновление от `setFiles` успевает отрисоваться до `finally`
		// цепочки: эффект очищается, и флаг, снятый под `cancelled`, залипает.
		// Синхронный thenable воспроизводит этот порядок.
		const load = () => ({
			// oxlint-disable-next-line unicorn/no-thenable -- список без микрозадачи
			then(resolve: (value: VehicleFile[]) => void) {
				resolve([file('ank_mk38')])

				return Promise.resolve([])
			}
		}) as unknown as Promise<VehicleFile[]>

		render(<TransferHarness client={transferClient()} load={load} />)

		await startExport()
		await screen.findByText('ANK MK38')

		expect(document.querySelector('.epf-transfer-loading')).toBeNull()
	})

	it('догружает прицепы при переключении вкладки импорта', async () => {
		const load = vi.fn(async (category: VehicleCategory) => (
			category === 'trucks' ? [file('ank_mk38')] : [file('trailer_a')]
		))
		const client = scanning({
			files: [scanned('all.epf', [
				entry('ank_mk38'),
				entry('trailer_a', { isTrailer: true })
			])]
		})

		render(<TransferHarness client={client} load={load} />)

		await startImport()

		await screen.findByText('ANK MK38')

		// При импорте состав второй категории известен из сканирования.
		expect(screen.getByText(`${UI.lists.trailersCategory} (1)`)).toBeInTheDocument()
		expect(load).toHaveBeenCalledTimes(1)
		expect(load).toHaveBeenCalledWith('trucks')

		fireEvent.click(within(screen.getByRole('radiogroup')).getAllByRole('radio')[1])

		expect(await screen.findByText('TRAILER A')).toBeInTheDocument()
		expect(load).toHaveBeenCalledTimes(2)
		expect(load).toHaveBeenLastCalledWith('trailers')

		// Файл прицепа найден в загруженном архиве: строка доступна.
		expect(transferRow(TRAILER)).toHaveAttribute('aria-disabled', 'false')
	})

	it('переключает строку клавиатурой и сохраняет role="checkbox"', async () => {
		const client = scanning({ files: [scanned('first.epf', [entry('ank_mk38')])] })

		renderTransfer({ client, files: { trucks: [file('ank_mk38')] } })

		await startImport()

		await screen.findByText('ANK MK38')

		const row = transferRow(ANK)

		expect(row).toHaveAttribute('role', 'checkbox')
		expect(row).toHaveAttribute('aria-checked', 'false')

		row.focus()
		await userEvent.keyboard('{Enter}')

		expect(row).toHaveAttribute('aria-checked', 'true')
		expect(screen.getByText(selectedText(1))).toBeInTheDocument()

		await userEvent.keyboard(' ')

		expect(row).toHaveAttribute('aria-checked', 'false')
		expect(screen.getByText(selectedText(0))).toBeInTheDocument()
	})

	it('фильтрует строки по источнику, классу и поиску как основной список', () => {
		const scan: EpfScanReport = {
			files: [
				scanned('all.epf', [
					entry('ank_mk38'),
					entry('kenworth_963', { modName: 'mod_a' }),
					entry('zikz_5368', { dlc: 'dlc_a' }),
					// Записи нет в архиве: строка недоступна.
					entry('western_star_6900')
				])
			]
		}
		const files = [
			file('ank_mk38', { truckType: 'HEAVY' }),
			file('kenworth_963', { truckType: 'HEAVY', modName: 'mod_a' }),
			file('zikz_5368', { truckType: 'OFFROAD', dlc: 'dlc_a' })
		]
		const rows = buildImportRows(scan, 'trucks', files)
		const keys = (filters: TransferFilters) => filterTransferRows(rows, filters).map(row => row.key)
		const mod = 'kenworth_963|false||mod_a'
		const dlc = 'zikz_5368|false|dlc_a|'
		const missing = 'western_star_6900|false||'

		expect(keys({ source: 'all', truckType: '', search: '' }))
			.toEqual([ANK, mod, dlc, missing])
		expect(keys({ source: 'main', truckType: '', search: '' })).toEqual([ANK])
		expect(keys({ source: 'mods', truckType: '', search: '' })).toEqual([mod])
		expect(keys({ source: 'dlc', truckType: '', search: '' })).toEqual([dlc])
		expect(keys({ source: 'all', truckType: 'HEAVY', search: '' })).toEqual([ANK, mod])
		expect(keys({ source: 'all', truckType: 'OFFROAD', search: '' })).toEqual([dlc])
		expect(keys({ source: 'all', truckType: '', search: 'ken' })).toEqual([mod])
		expect(keys({ source: 'all', truckType: '', search: 'zikz 5' })).toEqual([dlc])
		expect(keys({ source: 'mods', truckType: 'HEAVY', search: '' })).toEqual([mod])
		expect(keys({ source: 'dlc', truckType: 'HEAVY', search: '' })).toEqual([])

		// Прямой предикат совпадает с `filterVehicles` на всём наборе фильтров.
		const sources: VehicleSource[] = ['all', 'main', 'dlc', 'mods']
		const types = ['', 'HEAVY', 'OFFROAD', 'SCOUT']
		const searches = ['', 'ken', 'zikz 5', 'western star']

		for (const source of sources) {
			for (const truckType of types) {
				for (const search of searches) {
					const filters: TransferFilters = { source, truckType, search }
					const expected = rows
						.filter(row => matchesPreviousFilter(row, filters))
						.map(row => row.key)

					expect(keys(filters)).toEqual(expected)
				}
			}
		}
	})

	it('фильтрует список модалки по источнику и классу', async () => {
		const client = scanning({
			files: [scanned('all.epf', [
				entry('ank_mk38'),
				entry('kenworth_963', { modName: 'mod_a' }),
				entry('zikz_5368', { dlc: 'dlc_a' })
			])]
		})

		renderTransfer({
			client,
			files: {
				trucks: [
					file('ank_mk38', { truckType: 'OFFROAD' }),
					file('kenworth_963', { truckType: 'HEAVY', modName: 'mod_a' }),
					file('zikz_5368', { truckType: 'HEAVY', dlc: 'dlc_a' })
				]
			}
		})

		await startImport()

		await screen.findByText('ANK MK38')

		const filters = document.querySelector('.epf-transfer-filters') as HTMLElement

		// Источник «Моды»: остаётся только файл мода.
		await userEvent.click(within(filters).getAllByRole('combobox')[0])
		await userEvent.click(await screen.findByTitle(UI.lists.modsSource))

		await waitFor(() => expect(screen.queryByText('ANK MK38')).not.toBeInTheDocument())
		expect(document.querySelector('[data-transfer-key="kenworth_963|false||mod_a"]')).not.toBeNull()
		expect(document.querySelector(`[data-transfer-key="${ZIKZ}"]`)).toBeNull()

		// «Все источники» и класс «Тяжёлый»: остаются оба тяжёлых файла.
		await userEvent.click(within(filters).getAllByRole('combobox')[0])
		await userEvent.click(await screen.findByTitle(UI.lists.allSources))
		await userEvent.click(within(filters).getAllByRole('combobox')[1])
		await userEvent.click(await screen.findByTitle(UI.lists.heavyType))

		await waitFor(() => expect(screen.queryByText('ANK MK38')).not.toBeInTheDocument())
		expect(document.querySelector('[data-transfer-key="kenworth_963|false||mod_a"]')).not.toBeNull()
		expect(document.querySelector('[data-transfer-key="zikz_5368|false|dlc_a|"]')).not.toBeNull()
	})
})

/**
 * Прежнее поведение фильтра модалки: эталон для сравнения с прямым предикатом.
 * @param row Строка модалки.
 * @param filters Фильтры модалки.
 * @returns Подходит ли строка фильтрам.
 */
function matchesPreviousFilter(row: TransferRow, filters: TransferFilters): boolean {
	if (!row.available) {
		return filters.source === 'all'
			&& filters.truckType === ''
			&& matchesVehicleSearch(row.file, filters.search, row.name)
	}

	return filterVehicles([row.file], {
		source: filters.source,
		truckType: filters.truckType,
		search: filters.search,
		label: () => row.name
	}).length > 0
}
