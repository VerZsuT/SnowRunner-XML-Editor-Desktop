import type { AiExitReportDto, AiSetupDto, AiStatusDto } from '@/api/ai'
import type { ArchiveStatusDto, DocumentInfo } from '@/api/bindings'
import type { AiModeClient } from '@/components/ai-mode'
import {
	AiModeDialogs,
	AiModeModal,
	AiModeOverlay,
	AiModeProvider,
	formatTime,
	useAiMode
} from '@/components/ai-mode'
import type { ArchiveGuardClient } from '@/components/archive-guard'
import { ArchiveGuardProvider } from '@/components/archive-guard'
import { registerConfig } from '@/config'
import { Lang, LOCALES } from '@/utilities/localization'
import { formatString } from '@/utilities/strings'
import { App as AntApp } from 'antd'
import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

/** Тексты режима AI русского интерфейса. */
const ai = LOCALES[Lang.ru].ai

/** Время режима для проверки формата `ЧЧ:ММ`. */
const TIME = new Date(2026, 0, 1, 14, 32).toISOString()

/** Время подключения клиента. */
const CONNECTED = new Date(2026, 0, 1, 12, 5).toISOString()

/** Статус режима AI по умолчанию: MCP включён, режим выключен. */
function aiStatus(overrides: Partial<AiStatusDto> = {}): AiStatusDto {
	return {
		mcpEnabled: true,
		active: false,
		since: null,
		backup: null,
		writeAccess: false,
		pending: null,
		grants: [],
		calls: [],
		sessions: [],
		dirty: [],
		openDocuments: [],
		operation: null,
		idleExitAt: null,
		...overrides
	}
}

/** Данные подключения MCP-клиента. */
function setup(): AiSetupDto {
	return {
		exePath: 'C:/Program Files/SXMLE/SnowRunnerXMLEditor.exe',
		args: ['--mcp'],
		dataRoot: 'C:/data',
		archivePath: 'D:/Games/initial.pak',
		mcpEnabled: true
	}
}

/** Открытый документ. */
function documentInfo(name = 'ank_mk38', dirty = true): DocumentInfo {
	return {
		docId: 'doc-1',
		kind: 'truck',
		name,
		path: `C:/data/mainTemp/[media]/classes/trucks/${name}.xml`,
		archiveName: `classes/trucks/${name}.xml`,
		dlc: null,
		modName: null,
		revision: 1,
		dirty
	}
}

/** Отчёт о выходе из режима. */
function exitReport(overrides: Partial<AiExitReportDto> = {}): AiExitReportDto {
	return {
		saved: [],
		entriesSaved: 0,
		discarded: 0,
		backup: null,
		leftover: [],
		archive: archiveStatus(),
		...overrides
	}
}

/** Состояние архива для отчёта и провайдера защиты. */
function archiveStatus(overrides: Partial<ArchiveStatusDto> = {}): ArchiveStatusDto {
	return {
		path: 'D:/Games/initial.pak',
		state: 'ok',
		previousInitial: false,
		editedCount: 0,
		markerPresent: false,
		writable: true,
		gameRunning: false,
		...overrides
	}
}

/** Клиент режима AI с подставными ответами. */
function client(overrides: Partial<AiModeClient> = {}): AiModeClient {
	return {
		status: vi.fn(async () => aiStatus()),
		enter: vi.fn(async () => aiStatus({ active: true, since: TIME })),
		exit: vi.fn(async () => exitReport()),
		setup: vi.fn(async () => setup()),
		deny: vi.fn(async () => aiStatus()),
		approve: vi.fn(async () => aiStatus()),
		revoke: vi.fn(async () => aiStatus()),
		copy: vi.fn(async () => {}),
		...overrides
	}
}

/** Клиент защиты архива с заданным состоянием. */
function archiveClient(status: ArchiveStatusDto): ArchiveGuardClient {
	return {
		status: vi.fn(async () => status),
		refresh: vi.fn(),
		subscribe: vi.fn(async () => () => {}),
		reload: vi.fn()
	}
}

/** Кнопка, открывающая модалку: проверяет настоящий путь через контекст. */
function OpenModal() {
	const mode = useAiMode()

	return <button onClick={mode.openModal}>open-ai</button>
}

/** Рисует провайдер с модалкой и диалогами. */
function renderModal(fake: AiModeClient, options: {
	onOpenSettings?: () => void
	onFilesChanged?: () => void
	archive?: ArchiveStatusDto
} = {}) {
	const content = (
		<AiModeProvider
			client={fake}
			onOpenSettings={options.onOpenSettings}
			onFilesChanged={options.onFilesChanged}
		>
			<OpenModal />
			<AiModeModal />
			<AiModeDialogs />
		</AiModeProvider>
	)

	return render(
		<AntApp>
			{options.archive
				? <ArchiveGuardProvider client={archiveClient(options.archive)}>{content}</ArchiveGuardProvider>
				: content}
		</AntApp>
	)
}

/** Открывает модалку и дожидается заголовка. */
async function openModal() {
	const user = userEvent.setup()

	await user.click(screen.getByText('open-ai'))
	expect(await screen.findByText(ai.title)).toBeInTheDocument()

	return user
}

describe('AiModeModal', () => {
	beforeEach(() => {
		registerConfig()
	})

	it('показывает, что MCP выключен, и открывает настройки', async () => {
		const onOpenSettings = vi.fn()
		const fake = client({ status: vi.fn(async () => aiStatus({ mcpEnabled: false })) })

		renderModal(fake, { onOpenSettings })

		const user = await openModal()

		expect(await screen.findByText(ai.mcpOff)).toBeInTheDocument()
		expect(screen.getAllByText(ai.mcpOffHint).length).toBeGreaterThan(0)

		await user.click(screen.getAllByRole('button', { name: ai.openSettings })[0])

		expect(onOpenSettings).toHaveBeenCalledTimes(1)
	})

	it('показывает режим «только чтение» и открывает диалог входа', async () => {
		const fake = client()

		renderModal(fake)

		const user = await openModal()

		expect(await screen.findByText(ai.readOnly)).toBeInTheDocument()
		await user.click(screen.getByRole('button', { name: ai.enter }))

		expect(await screen.findByText(ai.enterTitle)).toBeInTheDocument()
		expect(screen.getByText(ai.enterText)).toBeInTheDocument()
	})

	it('показывает запись с временем и кнопку выхода', async () => {
		const fake = client({
			status: vi.fn(async () => aiStatus({ active: true, writeAccess: true, since: TIME })),
			exit: vi.fn(async () => exitReport({ saved: [], discarded: 0 }))
		})

		renderModal(fake)

		const user = await openModal()

		expect(await screen.findByText(formatString(ai.writeSince, '14:32'))).toBeInTheDocument()

		await user.click(screen.getByRole('button', { name: ai.exit }))

		expect(fake.exit).toHaveBeenCalledWith(true)
	})

	it('показывает подключённых клиентов вместо конфигураций', async () => {
		const fake = client({
			status: vi.fn(async () => aiStatus({
				sessions: [{
					client: 'Claude Desktop',
					version: '0.7.0',
					connectedAt: CONNECTED,
					lastCallAt: null
				}]
			}))
		})

		renderModal(fake)

		await openModal()

		expect(await screen.findByText('Claude Desktop')).toBeInTheDocument()
		expect(screen.getByText('0.7.0')).toBeInTheDocument()
		expect(screen.getByText(new RegExp(ai.noLastCall))).toBeInTheDocument()
	})

	it('показывает вкладки клиентов с JSON и копирует конфигурацию', async () => {
		const fake = client()

		renderModal(fake)

		const user = await openModal()

		for (const name of ['Claude Desktop', 'Cursor', 'VS Code', 'Codex']) {
			expect(await screen.findByText(name)).toBeInTheDocument()
		}

		await user.click(screen.getByText('Cursor'))
		await user.click(screen.getAllByRole('button', { name: ai.copy })[0])

		await waitFor(() => expect(fake.copy).toHaveBeenCalledTimes(1))
		expect(vi.mocked(fake.copy).mock.calls[0][0]).toContain(setup().exePath)
	})

	it('блокирует вход при открытом документе', async () => {
		const fake = client({
			status: vi.fn(async () => aiStatus({
				openDocuments: [documentInfo('ank_mk38', false)]
			}))
		})

		renderModal(fake)

		await openModal()

		expect((await screen.findAllByText(new RegExp(ai.enterBlocked))).length).toBeGreaterThan(0)
		expect(screen.getByRole('button', { name: ai.enter })).toBeDisabled()
		expect(await screen.findByText(/ank_mk38/)).toBeInTheDocument()
	})

	it('не предупреждает о закрытии документов в активном режиме', async () => {
		// Документы открыл агент: они закроются при выходе, а не мешают входу.
		const fake = client({
			status: vi.fn(async () => aiStatus({
				active: true,
				writeAccess: true,
				since: TIME,
				openDocuments: [documentInfo('ank_mk38', false)]
			}))
		})

		renderModal(fake)

		await openModal()

		expect(screen.queryByText(new RegExp(ai.enterBlocked))).not.toBeInTheDocument()
		expect(screen.queryByText(/ank_mk38/)).not.toBeInTheDocument()
	})

	it('показывает карточку разрешений и отзывает доступ', async () => {
		const grant = {
			mode: 'write',
			archiveName: '[media]/_templates/strings/ru.str',
			since: TIME
		}
		const fake = client({
			status: vi.fn(async () => aiStatus({ active: true, writeAccess: true, since: TIME, grants: [grant] })),
			revoke: vi.fn(async () => aiStatus())
		})

		renderModal(fake)

		const user = await openModal()

		expect(await screen.findByText(grant.archiveName)).toBeInTheDocument()
		expect(screen.getByText(ai.grantWrite)).toBeInTheDocument()

		await user.click(screen.getByRole('button', { name: ai.grantRevoke }))

		expect(fake.revoke).toHaveBeenCalledWith('write', grant.archiveName)
	})

	it('показывает пустую карточку разрешений', async () => {
		const fake = client()

		renderModal(fake)

		await openModal()

		expect(await screen.findByText(ai.grantsEmpty)).toBeInTheDocument()
	})

	it('показывает журнал вызовов', async () => {
		const fake = client({
			status: vi.fn(async () => aiStatus({
				calls: [
					{ at: TIME, tool: 'sxmle_status', target: 'ank_mk38', ok: true, ms: 12, code: null },
					{ at: TIME, tool: 'sxmle_get_vehicle', target: null, ok: false, ms: 3, code: 'notFound' }
				]
			}))
		})

		renderModal(fake)

		await openModal()

		expect(await screen.findByText('sxmle_status')).toBeInTheDocument()
		expect(screen.getByText('sxmle_get_vehicle')).toBeInTheDocument()
		expect(screen.getByText('12 ms')).toBeInTheDocument()
		expect(screen.getByText(formatString(ai.callFailed, 'notFound'))).toBeInTheDocument()
		expect(screen.getByText(ai.callOk)).toBeInTheDocument()
	})

	it('предупреждает о запущенной игре в диалоге входа', async () => {
		registerConfig({ initialPath: 'D:/Games/initial.pak' })
		const fake = client()

		renderModal(fake, { archive: archiveStatus({ writable: false, gameRunning: true }) })

		const user = await openModal()

		await waitFor(() => expect(screen.getAllByText(ai.gameRunning).length).toBeGreaterThan(0))
		await user.click(screen.getByRole('button', { name: ai.enter }))

		expect(await screen.findByText(ai.gameRunningEnter)).toBeInTheDocument()
	})
})

describe('AiModeDialogs', () => {
	beforeEach(() => {
		registerConfig()
	})

	it('сохраняет документы при выходе с несохранёнными правками', async () => {
		const onFilesChanged = vi.fn()
		const fake = client({
			status: vi.fn(async () => aiStatus({ active: true, writeAccess: true, since: TIME, dirty: [documentInfo()] }))
		})

		render(
			<AntApp>
				<AiModeProvider client={fake} onFilesChanged={onFilesChanged}>
					<AiModeOverlay />
					<AiModeDialogs />
				</AiModeProvider>
			</AntApp>
		)

		const user = userEvent.setup()

		await user.click(await screen.findByRole('button', { name: ai.overlayExit }))

		expect(await screen.findByText(ai.exitDirtyTitle)).toBeInTheDocument()
		await user.click(screen.getByRole('button', { name: ai.exitSave }))

		await waitFor(() => expect(fake.exit).toHaveBeenCalledWith(true))
		expect(onFilesChanged).toHaveBeenCalledTimes(1)
	})

	it('отменяет изменения при выходе', async () => {
		const fake = client({
			status: vi.fn(async () => aiStatus({ active: true, writeAccess: true, since: TIME, dirty: [documentInfo()] }))
		})

		render(
			<AntApp>
				<AiModeProvider client={fake}>
					<AiModeOverlay />
					<AiModeDialogs />
				</AiModeProvider>
			</AntApp>
		)

		const user = userEvent.setup()

		await user.click(await screen.findByRole('button', { name: ai.overlayExit }))
		await user.click(await screen.findByRole('button', { name: ai.exitDiscard }))

		await waitFor(() => expect(fake.exit).toHaveBeenCalledWith(false))
	})

	it('показывает запрос режима AI и отклоняет его', async () => {
		const pending = {
			kind: 'mode',
			reason: 'Нужно поменять момент двигателя',
			at: TIME,
			client: 'Cursor',
			entries: null,
			mode: null
		}
		const fake = client({ status: vi.fn(async () => aiStatus({ pending })) })

		render(
			<AntApp>
				<AiModeProvider client={fake}>
					<AiModeDialogs />
				</AiModeProvider>
			</AntApp>
		)

		expect(await screen.findByText(formatString(ai.requestMode, pending.reason))).toBeInTheDocument()
		expect(screen.getByText(formatString(ai.requestClient, pending.client))).toBeInTheDocument()

		await userEvent.click(screen.getByRole('button', { name: ai.deny }))

		await waitFor(() => expect(fake.deny).toHaveBeenCalledTimes(1))
	})

	it('показывает запрос агента без открытой модалки', async () => {
		const pending = {
			kind: 'mode',
			reason: 'Нужно поменять момент двигателя',
			at: TIME,
			client: 'Cursor',
			entries: null,
			mode: null
		}
		let answered = false
		const fake = client({
			// Первый опрос — без запроса: агент обращается позже, модалка закрыта.
			status: vi.fn(async () => {
				if (answered) {
					return aiStatus({ pending })
				}

				answered = true

				return aiStatus()
			})
		})

		render(
			<AntApp>
				<AiModeProvider client={fake}>
					<AiModeDialogs />
				</AiModeProvider>
			</AntApp>
		)

		expect(
			await screen.findByText(
				formatString(ai.requestMode, pending.reason),
				{},
				{ timeout: 3000 }
			)
		).toBeInTheDocument()
	})

	it('показывает запрос доступа к записям архива и разрешает его', async () => {
		const pending = {
			kind: 'archive',
			reason: 'Правка строк интерфейса',
			at: TIME,
			client: 'Claude Desktop',
			entries: ['[media]/_templates/strings/ru.str', '[media]/_templates/strings/en.str'],
			mode: 'write'
		}
		const fake = client({ status: vi.fn(async () => aiStatus({ pending })) })

		render(
			<AntApp>
				<AiModeProvider client={fake}>
					<AiModeDialogs />
				</AiModeProvider>
			</AntApp>
		)

		expect(await screen.findByText(formatString(ai.requestArchive, pending.reason))).toBeInTheDocument()
		expect(screen.getByText(ai.grantWrite)).toBeInTheDocument()

		for (const entry of pending.entries) {
			expect(screen.getByText(entry)).toBeInTheDocument()
		}

		await userEvent.click(screen.getByRole('button', { name: ai.allow }))

		await waitFor(() => expect(fake.approve).toHaveBeenCalledWith(false))
		expect(fake.enter).not.toHaveBeenCalled()
	})

	it('запоминает разрешение по галочке «Больше не спрашивать»', async () => {
		const pending = {
			kind: 'archive',
			reason: 'Чтение строк интерфейса',
			at: TIME,
			client: 'Cursor',
			entries: ['*'],
			mode: 'read'
		}
		const fake = client({ status: vi.fn(async () => aiStatus({ pending })) })

		render(
			<AntApp>
				<AiModeProvider client={fake}>
					<AiModeDialogs />
				</AiModeProvider>
			</AntApp>
		)

		expect(await screen.findByText(ai.allEntries)).toBeInTheDocument()
		expect(screen.getByText(ai.grantRead)).toBeInTheDocument()

		await userEvent.click(screen.getByRole('checkbox', { name: ai.dontAsk }))
		await userEvent.click(screen.getByRole('button', { name: ai.allow }))

		await waitFor(() => expect(fake.approve).toHaveBeenCalledWith(true))
	})
})

describe('AiModeOverlay', () => {
	beforeEach(() => {
		registerConfig()
	})

	it('не показывается без активного режима', async () => {
		const fake = client()

		render(
			<AntApp>
				<AiModeProvider client={fake}>
					<AiModeOverlay />
				</AiModeProvider>
			</AntApp>
		)

		await waitFor(() => expect(fake.status).toHaveBeenCalled())

		expect(screen.queryByText(ai.overlayTitle)).not.toBeInTheDocument()
	})

	it('показывает заголовок, последние вызовы и кнопку выхода', async () => {
		const calls = Array.from({ length: 6 }, (_, index) => ({
			at: TIME,
			tool: `sxmle_tool_${index}`,
			target: null,
			ok: true,
			ms: index,
			code: null
		}))
		const fake = client({
			status: vi.fn(async () => aiStatus({ active: true, writeAccess: true, since: TIME, calls }))
		})

		render(
			<AntApp>
				<AiModeProvider client={fake}>
					<AiModeOverlay />
				</AiModeProvider>
			</AntApp>
		)

		expect(await screen.findByText(ai.overlayTitle)).toBeInTheDocument()
		expect(screen.getByText(ai.overlayText)).toBeInTheDocument()
		expect(screen.getByText('sxmle_tool_0')).toBeInTheDocument()
		expect(screen.getByText('sxmle_tool_4')).toBeInTheDocument()
		expect(screen.queryByText('sxmle_tool_5')).not.toBeInTheDocument()
		expect(screen.getByRole('button', { name: ai.overlayExit })).toBeInTheDocument()
	})

	it('скрывает надпись о сохранении после завершения операции', async () => {
		let saving = true
		const fake = client({
			status: vi.fn(async () => aiStatus({
				active: true,
				writeAccess: true,
				since: TIME,
				operation: saving ? 'saveDocuments' : null
			}))
		})

		render(
			<AntApp>
				<AiModeProvider client={fake}>
					<AiModeOverlay />
				</AiModeProvider>
			</AntApp>
		)

		expect(await screen.findByText(new RegExp(ai.overlaySaving))).toBeInTheDocument()

		saving = false

		await waitFor(
			() => expect(screen.queryByText(new RegExp(ai.overlaySaving))).not.toBeInTheDocument(),
			{ timeout: 3000 }
		)
	})

	it('выходит из режима без несохранённых документов', async () => {
		const fake = client({
			status: vi.fn(async () => aiStatus({ active: true, writeAccess: true, since: TIME }))
		})

		render(
			<AntApp>
				<AiModeProvider client={fake}>
					<AiModeOverlay />
				</AiModeProvider>
			</AntApp>
		)

		await userEvent.click(await screen.findByRole('button', { name: ai.overlayExit }))

		await waitFor(() => expect(fake.exit).toHaveBeenCalledWith(true))
	})
})

describe('AiModeProvider', () => {
	beforeEach(() => {
		registerConfig()
	})

	it('копирует конфигурацию через контекст', async () => {
		const fake = client()

		render(
			<AntApp>
				<AiModeProvider client={fake}>
					<CopyConfigButton />
				</AiModeProvider>
			</AntApp>
		)

		await userEvent.click(screen.getByText('copy-config'))

		await waitFor(() => expect(fake.copy).toHaveBeenCalledTimes(1))
		expect(vi.mocked(fake.copy).mock.calls[0][0]).toContain(setup().exePath)
	})
})

/** Кнопка пункта меню «Скопировать конфигурацию». */
function CopyConfigButton() {
	const mode = useAiMode()

	return <button onClick={mode.copyConfig}>copy-config</button>
}

describe('локализация режима AI', () => {
	it('содержит одинаковый набор ключей `ai` во всех четырёх языках', () => {
		const reference = Object.keys(LOCALES[Lang.ru].ai).sort()

		expect(reference.length).toBeGreaterThan(0)

		for (const lang of Object.values(Lang)) {
			expect(Object.keys(LOCALES[lang].ai).sort(), lang).toEqual(reference)
		}
	})

	it('форматирует время `ЧЧ:ММ`', () => {
		expect(formatTime(TIME)).toBe('14:32')
		expect(formatTime(null)).toBe('—')
		expect(formatTime('не дата')).toBe('не дата')
	})
})
