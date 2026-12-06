import type { ArchiveState, RefreshResultDto } from '@/api/archive'
import type { ArchiveGuardClient } from '@/components/archive-guard'
import { ArchiveGuardProvider, ArchiveLockedBanner, useArchiveGuard } from '@/components/archive-guard'
import { registerConfig } from '@/config'
import { Lang, LOCALES } from '@/utilities/localization'
import { App as AntApp } from 'antd'
import { act, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { ReactNode } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

/** Путь к архиву игры. */
const ARCHIVE = 'D:/Games/SnowRunner/en_us/preload/paks/client/initial.pak'

/** Тексты операций русского интерфейса. */
const operations = LOCALES[Lang.ru].operations

/** Тексты режима AI: баннер о запущенной игре. */
const ai = LOCALES[Lang.ru].ai

/** Показывает состояние защиты для проверки режима чтения. */
function Probe() {
	const { state, readOnly } = useArchiveGuard()

	return <span data-testid="probe">{`${state}:${readOnly}`}</span>
}

/** Отчёт о перечитывании архива. */
function refreshResult(overrides: Partial<RefreshResultDto> = {}): RefreshResultDto {
	return {
		files: 3,
		bytes: 100,
		durationMs: 1,
		previousInitial: true,
		leftover: null,
		cancelled: false,
		...overrides
	}
}

/** Клиент защиты архива с подставными ответами. */
function client(overrides: Partial<ArchiveGuardClient> = {}): ArchiveGuardClient {
	return {
		status: vi.fn().mockResolvedValue({
			path: ARCHIVE,
			state: 'changed',
			previousInitial: false,
			editedCount: 0,
			markerPresent: false,
			writable: true,
			gameRunning: false
		}),
		refresh: vi.fn().mockResolvedValue(refreshResult()),
		subscribe: vi.fn().mockResolvedValue(() => {}),
		reload: vi.fn(),
		...overrides
	}
}

/** Ответ состояния архива. */
function status(
	state: ArchiveState,
	previousInitial = false,
	writable = true,
	gameRunning = false
) {
	return {
		path: ARCHIVE,
		state,
		previousInitial,
		editedCount: 0,
		markerPresent: false,
		writable,
		gameRunning
	}
}

/** Показывает полный статус и умеет его перечитывать. */
function StatusProbe() {
	const { status, refreshStatus } = useArchiveGuard()

	return (
		<>
			<span data-testid="status">{status?.state ?? 'null'}</span>
			<button onClick={refreshStatus}>refresh</button>
		</>
	)
}

/** Рисует провайдер внутри antd App: сообщения показываются через него. */
function renderGuard(
	fake: ArchiveGuardClient,
	options: { ready?: boolean, children?: ReactNode } = {}
) {
	const { ready = true, children } = options

	return render(
		<AntApp>
			<ArchiveGuardProvider ready={ready} client={fake}>
				<ArchiveLockedBanner />
				{children ?? <Probe />}
			</ArchiveGuardProvider>
		</AntApp>
	)
}

describe('ArchiveGuardProvider', () => {
	beforeEach(() => {
		registerConfig({ initialPath: ARCHIVE })
	})

	it('не проверяет архив до готовности файлов игры', async () => {
		const fake = client()

		renderGuard(fake, { ready: false })

		await act(async () => {})

		expect(fake.status).not.toHaveBeenCalled()
		expect(screen.getByTestId('probe')).toHaveTextContent('null:false')
	})

	it('показывает окно при изменившемся архиве', async () => {
		renderGuard(client())

		expect(await screen.findByText('Архив изменился')).toBeInTheDocument()
		expect(screen.getByTestId('probe')).toHaveTextContent('changed:true')
	})

	it('перечитывает архив и перезагружает окно', async () => {
		const fake = client()

		renderGuard(fake)

		await userEvent.click(await screen.findByRole('button', { name: 'Перечитать архив' }))

		await waitFor(() => expect(fake.refresh).toHaveBeenCalledTimes(1))
		expect(fake.reload).toHaveBeenCalledTimes(1)
	})

	it('показывает окно прогресса, пока архив перечитывается', async () => {
		let finish: ((result: RefreshResultDto) => void) | undefined
		const fake = client({
			refresh: vi.fn(() => new Promise<RefreshResultDto>(resolve => {
				finish = resolve
			}))
		})

		renderGuard(fake)

		await userEvent.click(await screen.findByRole('button', { name: 'Перечитать архив' }))

		expect(await screen.findByText('Перечитывание архива')).toBeInTheDocument()

		await act(async () => finish?.(refreshResult()))

		await waitFor(() => expect(screen.queryByText('Перечитывание архива')).not.toBeInTheDocument())
		expect(fake.reload).toHaveBeenCalledTimes(1)
	})

	it('сообщает об отмене перечитывания и не перезагружает окно', async () => {
		const fake = client({
			refresh: vi.fn().mockResolvedValue(refreshResult({ files: 0, cancelled: true }))
		})

		renderGuard(fake)

		await userEvent.click(await screen.findByRole('button', { name: 'Перечитать архив' }))

		expect(await screen.findByText(operations.cancelled)).toBeInTheDocument()
		expect(fake.reload).not.toHaveBeenCalled()
		expect(screen.getByText('Архив изменился')).toBeInTheDocument()
	})

	it('прячет окно по отмене, оставляя режим чтения', async () => {
		const fake = client()

		renderGuard(fake)

		await userEvent.click(await screen.findByRole('button', { name: 'Отмена' }))

		await waitFor(() => expect(screen.queryByText('Архив изменился')).not.toBeInTheDocument())
		expect(screen.getByTestId('probe')).toHaveTextContent('changed:true')
		expect(fake.refresh).not.toHaveBeenCalled()
	})

	it('обновляет состояние по событию', async () => {
		let emit: ((state: ArchiveState) => void) | null = null
		const fake = client({
			status: vi.fn().mockResolvedValue(status('ok')),
			subscribe: vi.fn(async handler => {
				emit = handler

				return () => {}
			})
		})

		renderGuard(fake)

		await waitFor(() => expect(screen.getByTestId('probe')).toHaveTextContent('ok:false'))

		act(() => emit?.('changed'))

		expect(await screen.findByText('Архив изменился')).toBeInTheDocument()
	})

	it('показывает окно для неизвестного состояния', async () => {
		const fake = client({ status: vi.fn().mockResolvedValue(status('unknown')) })

		renderGuard(fake)

		expect(await screen.findByText('Архив не проверен')).toBeInTheDocument()
		expect(screen.getByTestId('probe')).toHaveTextContent('unknown:true')
	})

	it('предупреждает о замене копии previous_initial', async () => {
		const fake = client({ status: vi.fn().mockResolvedValue(status('changed', true)) })

		renderGuard(fake)

		expect(await screen.findByText('Архив изменился')).toBeInTheDocument()
		expect(
			screen.getByText(/Копия backups\/previous_initial будет заменена/)
		).toBeInTheDocument()
	})

	it('хранит полный статус и перечитывает его по запросу', async () => {
		const fake = client({
			status: vi.fn()
				.mockResolvedValueOnce(status('ok'))
				.mockResolvedValue(status('changed', true))
		})

		renderGuard(fake, { children: <StatusProbe /> })

		await waitFor(() => expect(screen.getByTestId('status')).toHaveTextContent('ok'))
		expect(screen.queryByText('Архив изменился')).not.toBeInTheDocument()

		await userEvent.click(screen.getByRole('button', { name: 'refresh' }))

		expect(await screen.findByText('Архив изменился')).toBeInTheDocument()
		expect(screen.getByTestId('status')).toHaveTextContent('changed')
		expect(
			screen.getByText(/Копия backups\/previous_initial будет заменена/)
		).toBeInTheDocument()
	})

	it('показывает баннер, пока SnowRunner держит архив', async () => {
		const fake = client({ status: vi.fn().mockResolvedValue(status('ok', false, false, true)) })

		renderGuard(fake)

		expect(await screen.findByText(ai.gameRunning)).toBeInTheDocument()
	})

	it('показывает баннер, если архив не открывается на запись', async () => {
		const fake = client({ status: vi.fn().mockResolvedValue(status('ok', false, false, false)) })

		renderGuard(fake)

		expect(await screen.findByText(ai.gameRunning)).toBeInTheDocument()
	})

	it('не показывает баннер, когда архив доступен на запись', async () => {
		const fake = client({ status: vi.fn().mockResolvedValue(status('ok')) })

		renderGuard(fake)

		await waitFor(() => expect(screen.getByTestId('probe')).toHaveTextContent('ok:false'))
		expect(screen.queryByText(ai.gameRunning)).not.toBeInTheDocument()
	})
})
