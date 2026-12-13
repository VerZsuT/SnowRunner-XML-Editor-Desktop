import type { Config, DocumentInfo, LegacyCandidateDto, PathsDto } from '@/api/bindings'
import type { SettingsClient } from '@/components/settings'
import { SettingsModal } from '@/components/settings'
import { applyConfig, registerConfig } from '@/config'
import { Lang, LOCALES } from '@/utilities/localization'
import { App as AntApp } from 'antd'
import { act, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

/** Тексты режима AI русского интерфейса. */
const ai = LOCALES[Lang.ru].ai

/** Пути программы для отрисовки. */
function paths(): PathsDto {
	return {
		root: 'C:/app',
		dataRoot: 'C:/data',
		mode: 'installed',
		classes: 'C:/data/mainTemp/[media]/classes',
		mainTemp: 'C:/data/mainTemp',
		backupFolder: 'C:/data/backups',
		backupInitial: 'C:/data/backups/initial.pak',
		backupInitialData: 'C:/data/backups/previous_initial',
		modsTemp: 'C:/data/modsTemp',
		templates: 'C:/data/mainTemp/[media]/_templates',
		dlc: 'C:/data/mainTemp/[media]/_dlc',
		strings: 'C:/data/mainTemp/[strings]',
		jsons: 'C:/data/jsons',
		config: 'C:/data/jsons/config.json',
		edited: 'C:/data/jsons/edited.json',
		favorites: 'C:/data/jsons/favorites.json',
		mods: 'C:/data/jsons/mods.json',
		publicInfoUrl: 'https://example.com/version-info.json',
		updateUrl: 'https://example.com/releases'
	}
}

/** Конфигурация для отрисовки. */
function config(): Config {
	return {
		version: '2.0.0',
		lang: 'RU',
		buildType: 'prod',
		initialPath: 'C:/game/initial.pak',
		checkUpdates: true,
		useMods: true,
		openWhatsNew: false,
		advancedMode: false,
		aiMcp: false,
		runAsAdmin: true
	}
}

/** Клиент с подставными ответами. */
function client(overrides: Partial<SettingsClient> = {}): SettingsClient {
	return {
		config: vi.fn(async () => config()),
		saveConfig: vi.fn(async (next: Config) => next),
		paths: vi.fn(async () => paths()),
		switchMode: vi.fn(async (portable: boolean) => ({
			mode: portable ? 'portable' as const : 'installed' as const,
			dataRoot: 'C:/data',
			copied: 2
		})),
		restart: vi.fn(async () => {}),
		elevated: vi.fn(async () => false),
		relaunchAsAdmin: vi.fn(async () => true),
		quit: vi.fn(async () => {}),
		dirty: vi.fn(async () => []),
		scan: vi.fn(async () => []),
		reload: vi.fn(),
		...overrides
	}
}

/** Несохранённый документ для блокировки импорта. */
function dirtyDocument(): DocumentInfo {
	return {
		docId: '1',
		kind: 'truck',
		name: 'ank_mk38',
		path: 'C:/data/mainTemp/[media]/classes/trucks/ank_mk38.xml',
		archiveName: 'classes/trucks/ank_mk38.xml',
		dlc: null,
		modName: null,
		revision: 1,
		dirty: true
	}
}

/** Кандидат данных 1.4.0. */
function legacyCandidate(): LegacyCandidateDto {
	return {
		path: 'C:/Program Files/SnowRunnerXMLEditor/resources/app',
		installRoot: 'C:/Program Files/SnowRunnerXMLEditor',
		kind: 'installed',
		lang: 'RU',
		initialPath: null,
		initialPathExists: false,
		favorites: 0,
		edited: 0,
		mods: 0,
		backupInitial: false,
		backupDated: 0,
		previousInitial: false
	}
}

describe('SettingsModal', () => {
	beforeEach(() => {
		registerConfig()
	})

	it('показывает набор переключателей 1.4.0', async () => {
		render(
			<AntApp>
				<SettingsModal open onClose={() => {}} client={client()} />
			</AntApp>
		)

		expect(await screen.findByText('Язык программы')).toBeInTheDocument()

		for (const label of ['Обновлять программу', 'Редактировать модификации', 'Продвинутый режим']) {
			expect(screen.getByText(label)).toBeInTheDocument()
		}

		expect(screen.queryByText('Оптимизировать распаковку')).not.toBeInTheDocument()
		expect(screen.getAllByRole('switch')).toHaveLength(6)
	})

	it('показывает пояснение MCP-сервера при наведении', async () => {
		render(
			<AntApp>
				<SettingsModal open onClose={() => {}} client={client()} />
			</AntApp>
		)

		expect(await screen.findByText(ai.mcpSetting)).toBeInTheDocument()
		// Подсказка не занимает место в окне: она появляется только при наведении.
		expect(screen.queryByText(ai.mcpHint)).not.toBeInTheDocument()

		await userEvent.hover(screen.getByText(ai.mcpSetting))

		expect(await screen.findByText(ai.mcpHint)).toBeInTheDocument()
		expect(screen.getAllByRole('switch')[3]).not.toBeChecked()
	})

	it('показывает подсказку о копиях архива при наведении', async () => {
		const { backupLimit, backupLimitHint } = LOCALES[Lang.ru].settings

		render(
			<AntApp>
				<SettingsModal open onClose={() => {}} client={client()} />
			</AntApp>
		)

		expect(await screen.findByText(backupLimit)).toBeInTheDocument()
		expect(screen.queryByText(backupLimitHint)).not.toBeInTheDocument()

		await userEvent.hover(screen.getByText(backupLimit))

		expect(await screen.findByText(backupLimitHint)).toBeInTheDocument()
	})

	it('сохраняет aiMcp и перезапускает программу по подтверждению', async () => {
		const fake = client()

		render(
			<AntApp>
				<SettingsModal open onClose={() => {}} client={fake} />
			</AntApp>
		)

		await userEvent.click((await screen.findAllByRole('switch'))[3])

		await waitFor(() => expect(fake.saveConfig).toHaveBeenCalledWith(expect.objectContaining({ aiMcp: true })))

		await userEvent.click(await screen.findByRole('button', { name: ai.restartNow }))

		expect(fake.restart).toHaveBeenCalledTimes(1)
	})

	it('не перезапускает программу по кнопке «Позже»', async () => {
		const fake = client()

		render(
			<AntApp>
				<SettingsModal open onClose={() => {}} client={fake} />
			</AntApp>
		)

		await userEvent.click((await screen.findAllByRole('switch'))[3])
		await userEvent.click(await screen.findByRole('button', { name: ai.restartLater }))

		expect(fake.restart).not.toHaveBeenCalled()
	})

	it('предлагает перезапуск с правами администратора', async () => {
		const texts = LOCALES[Lang.ru].settings
		const fake = client({
			config: vi.fn(async () => ({ ...config(), runAsAdmin: false })),
			elevated: vi.fn(async () => false)
		})

		render(
			<AntApp>
				<SettingsModal open onClose={() => {}} client={fake} />
			</AntApp>
		)

		await userEvent.click((await screen.findAllByRole('switch'))[5])

		await waitFor(() => expect(fake.saveConfig).toHaveBeenCalledWith(expect.objectContaining({ runAsAdmin: true })))
		expect(await screen.findByRole('button', { name: texts.adminRestartNow })).toBeInTheDocument()

		await userEvent.click(await screen.findByRole('button', { name: texts.adminRestartNow }))

		expect(fake.relaunchAsAdmin).toHaveBeenCalledTimes(1)
		expect(fake.quit).toHaveBeenCalledTimes(1)
	})

	it('не предлагает перезапуск, если права уже есть', async () => {
		const texts = LOCALES[Lang.ru].settings
		const fake = client({
			config: vi.fn(async () => ({ ...config(), runAsAdmin: false })),
			elevated: vi.fn(async () => true)
		})

		render(
			<AntApp>
				<SettingsModal open onClose={() => {}} client={fake} />
			</AntApp>
		)

		await userEvent.click((await screen.findAllByRole('switch'))[5])

		await waitFor(() => expect(fake.saveConfig).toHaveBeenCalledWith(expect.objectContaining({ runAsAdmin: true })))
		expect(screen.queryByText(texts.adminRestart)).not.toBeInTheDocument()
	})

	it('не предлагает перезапуск при несохранённых документах', async () => {
		const texts = LOCALES[Lang.ru].settings
		const fake = client({
			config: vi.fn(async () => ({ ...config(), runAsAdmin: false })),
			elevated: vi.fn(async () => false),
			dirty: vi.fn(async () => [dirtyDocument()])
		})

		render(
			<AntApp>
				<SettingsModal open onClose={() => {}} client={fake} />
			</AntApp>
		)

		await userEvent.click((await screen.findAllByRole('switch'))[5])

		await waitFor(() => expect(fake.saveConfig).toHaveBeenCalledWith(expect.objectContaining({ runAsAdmin: true })))
		expect(await screen.findByText(texts.adminDirty)).toBeInTheDocument()
		expect(screen.queryByText(texts.adminRestart)).not.toBeInTheDocument()
		expect(fake.relaunchAsAdmin).not.toHaveBeenCalled()
	})

	it('сообщает, что запуск от администратора отменён', async () => {
		const texts = LOCALES[Lang.ru].settings
		const fake = client({
			config: vi.fn(async () => ({ ...config(), runAsAdmin: false })),
			elevated: vi.fn(async () => false),
			relaunchAsAdmin: vi.fn(async () => false)
		})

		render(
			<AntApp>
				<SettingsModal open onClose={() => {}} client={fake} />
			</AntApp>
		)

		await userEvent.click((await screen.findAllByRole('switch'))[5])
		await userEvent.click(await screen.findByRole('button', { name: texts.adminRestartNow }))

		expect(await screen.findByText(texts.adminDeclined)).toBeInTheDocument()
		expect(fake.quit).not.toHaveBeenCalled()
	})

	it('сохраняет переключатель обновлений', async () => {
		const fake = client()

		render(
			<AntApp>
				<SettingsModal open onClose={() => {}} client={fake} />
			</AntApp>
		)

		await userEvent.click((await screen.findAllByRole('switch'))[0])

		expect(fake.saveConfig).toHaveBeenCalledWith(expect.objectContaining({ checkUpdates: false }))
	})

	it('не теряет первую правку при быстрых переключениях', async () => {
		let release!: () => void
		const firstSave = new Promise<void>(resolve => {
			release = resolve
		})
		const saves: Config[] = []
		const saveConfig = vi.fn(async (next: Config) => {
			saves.push(next)

			if (saves.length === 1) {
				await firstSave
			}

			return next
		})
		const fake = client({ saveConfig })

		render(
			<AntApp>
				<SettingsModal open onClose={() => {}} client={fake} />
			</AntApp>
		)

		const switches = await screen.findAllByRole('switch')

		await userEvent.click(switches[0])
		await userEvent.click(switches[1])

		release()

		await waitFor(() => expect(saves).toHaveLength(2))
		expect(saves[1]).toEqual(expect.objectContaining({ checkUpdates: false, useMods: false }))
	})

	it('сохраняет язык и перезагружает окно', async () => {
		const fake = client()

		render(
			<AntApp>
				<SettingsModal open onClose={() => {}} client={fake} />
			</AntApp>
		)

		await userEvent.click(await screen.findByRole('combobox'))
		await userEvent.click(await screen.findByTitle('English'))

		expect(fake.saveConfig).toHaveBeenCalledWith(expect.objectContaining({ lang: 'EN' }))
		expect(fake.reload).toHaveBeenCalled()
	})

	it('не перезагружает окно, если язык не сохранён', async () => {
		const fake = client({
			saveConfig: vi.fn(async () => {
				throw new Error('нет доступа к файлу')
			})
		})

		render(
			<AntApp>
				<SettingsModal open onClose={() => {}} client={fake} />
			</AntApp>
		)

		await userEvent.click(await screen.findByRole('combobox'))
		await userEvent.click(await screen.findByTitle('English'))

		await waitFor(() => expect(fake.saveConfig).toHaveBeenCalled())
		expect(fake.reload).not.toHaveBeenCalled()
	})

	it('закрывается кнопкой Ok', async () => {
		const onClose = vi.fn()

		render(
			<AntApp>
				<SettingsModal open onClose={onClose} client={client()} />
			</AntApp>
		)

		await userEvent.click(await screen.findByRole('button', { name: 'Ok' }))

		expect(onClose).toHaveBeenCalledTimes(1)
	})

	it('переключает портативный режим и перезапускает программу', async () => {
		const fake = client()

		render(
			<AntApp>
				<SettingsModal open onClose={() => {}} client={fake} />
			</AntApp>
		)

		await userEvent.click((await screen.findAllByRole('switch'))[4])
		await userEvent.click(await screen.findByRole('button', { name: 'Портативная сборка' }))

		expect(fake.switchMode).toHaveBeenCalledWith(true)

		await userEvent.click(await screen.findByRole('button', { name: 'Перезапустить' }))

		expect(fake.restart).toHaveBeenCalled()
	})

	it('открывает перенос данных 1.4.0 с кандидатами', async () => {
		const fake = client({ scan: vi.fn(async () => [legacyCandidate()]) })

		render(
			<AntApp>
				<SettingsModal open onClose={() => {}} client={fake} />
			</AntApp>
		)

		await userEvent.click(await screen.findByRole('button', { name: 'Перенести данные 1.4.0' }))

		expect(await screen.findByText('Найдены данные 1.4.0')).toBeInTheDocument()
		expect(screen.getByText('C:/Program Files/SnowRunnerXMLEditor/resources/app')).toBeInTheDocument()
	})

	it('не открывает перенос данных при несохранённых документах', async () => {
		const fake = client({
			dirty: vi.fn(async () => [dirtyDocument()]),
			scan: vi.fn(async () => [legacyCandidate()])
		})

		render(
			<AntApp>
				<SettingsModal open onClose={() => {}} client={fake} />
			</AntApp>
		)

		await userEvent.click(await screen.findByRole('button', { name: 'Перенести данные 1.4.0' }))

		expect(await screen.findByText('Сначала сохраните правки открытых документов')).toBeInTheDocument()
		expect(fake.scan).not.toHaveBeenCalled()
		expect(screen.queryByText('Найдены данные 1.4.0')).not.toBeInTheDocument()
	})

	it('переводит окно вместе со сменой языка', async () => {
		registerConfig({ lang: Lang.ru })

		render(
			<AntApp>
				<SettingsModal open onClose={() => {}} client={client()} />
			</AntApp>
		)

		expect(await screen.findByText('Продвинутый режим')).toBeInTheDocument()

		act(() => {
			applyConfig({ lang: Lang.de })
		})

		expect(screen.getByText('Erweiterter Modus')).toBeInTheDocument()
		expect(screen.queryByText('Продвинутый режим')).not.toBeInTheDocument()
	})
})
