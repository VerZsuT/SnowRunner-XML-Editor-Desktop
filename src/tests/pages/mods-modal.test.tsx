import type * as OperationsApi from '@/api/operations'
import type { SyncModsResultDto } from '@/api/mods'
import { registerConfig } from '@/config'
import type { ModsClient } from '@/pages/lists/components/mods-modal'
import { ModsModal } from '@/pages/lists/components/mods-modal'
import { Lang, LOCALES } from '@/utilities/localization'
import { App as AntApp } from 'antd'
import { act, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

/** Подписчик прогресса операций, которого запоминает подменённый клиент. */
const progress = vi.hoisted(() => ({
	handler: null as ((value: OperationsApi.OperationProgress) => void) | null
}))

vi.mock('@/api/operations', async importOriginal => {
	const actual = await importOriginal<typeof OperationsApi>()

	return {
		...actual,
		onOperationProgress: (handler: (value: OperationsApi.OperationProgress) => void) => {
			progress.handler = handler

			return Promise.resolve(() => {
				progress.handler = null
			})
		}
	}
})

/** Промис, которым управляет тест. */
function deferred<T>() {
	let resolve!: (value: T) => void

	const promise = new Promise<T>(done => {
		resolve = done
	})

	return { promise, resolve }
}

/** Клиент окна модов с подставными ответами. */
function client(overrides: Partial<ModsClient> = {}): ModsClient {
	return {
		list: vi.fn(async () => []),
		find: vi.fn(async () => []),
		add: vi.fn(async () => []),
		remove: vi.fn(async () => []),
		sync: vi.fn(async () => ({ mods: [], cancelled: false })),
		...overrides
	}
}

/** Рисует окно модов с текстами русского интерфейса. */
function renderModal(mods: ModsClient) {
	const texts = LOCALES[Lang.ru]

	return render(
		<AntApp>
			<ModsModal
				open
				texts={texts.setup}
				closeText={texts.lists.close}
				onClose={() => {}}
				onChanged={() => {}}
				client={mods}
			/>
		</AntApp>
	)
}

describe('ModsModal', () => {
	beforeEach(() => {
		registerConfig()
		progress.handler = null
	})

	it('не показывает прогресс до синхронизации', async () => {
		renderModal(client())

		expect(await screen.findByText('Моды не добавлены')).toBeInTheDocument()

		// Даже случайное событие прогресса не рисует полоску без самой синхронизации.
		act(() => {
			progress.handler?.({ operation: 'syncMods', current: 1, total: 2, file: null })
		})

		expect(document.querySelector('.mods-modal-progress')).toBeNull()
		expect(screen.queryByRole('button', { name: 'Отмена' })).not.toBeInTheDocument()
	})

	it('показывает прогресс во время синхронизации и убирает после', async () => {
		const pending = deferred<SyncModsResultDto>()
		const sync = vi.fn(() => pending.promise)

		renderModal(client({ sync }))

		expect(await screen.findByText('Моды не добавлены')).toBeInTheDocument()

		await userEvent.click(screen.getByRole('button', { name: /Обновить моды/ }))

		// Объём ещё неизвестен: шкала есть, процентов и отмены нет.
		act(() => {
			progress.handler?.({ operation: 'syncMods', current: 0, total: 0, file: null })
		})

		expect(document.querySelector('.mods-modal-progress')).not.toBeNull()
		expect(screen.getByText('Сборка архива…')).toBeInTheDocument()
		expect(screen.queryByRole('button', { name: 'Отмена' })).not.toBeInTheDocument()

		act(() => {
			progress.handler?.({ operation: 'syncMods', current: 1, total: 2, file: null })
		})

		expect(screen.getByText('1 из 2')).toBeInTheDocument()
		expect(screen.getByRole('button', { name: 'Отмена' })).toBeInTheDocument()
		expect(screen.getByRole('button', { name: /Обновить моды/ })).toBeDisabled()

		await act(async () => {
			pending.resolve({ mods: [], cancelled: false })
		})

		// После ответа команды полоска убирается (окно живёт не меньше 300 мс).
		await waitFor(() => expect(document.querySelector('.mods-modal-progress')).toBeNull(), {
			timeout: 1500
		})
		expect(screen.getByRole('button', { name: /Обновить моды/ })).not.toBeDisabled()
	})

	it('фильтрует найденные моды по имени', async () => {
		const texts = LOCALES[Lang.ru].setup
		const find = vi.fn(async () => [
			{ name: 'Keny C-500', path: 'C:/Mods/Keny C-500.pak' },
			{ name: 'Extreme pow', path: 'C:/Mods/Extreme pow.pak' }
		])

		renderModal(client({ find }))

		expect(await screen.findByText('Keny C-500')).toBeInTheDocument()
		expect(screen.getByText('Extreme pow')).toBeInTheDocument()

		const filter = screen.getByPlaceholderText(texts.filterMods)

		await userEvent.type(filter, 'extreme')

		expect(screen.queryByText('Keny C-500')).not.toBeInTheDocument()
		expect(screen.getByText('Extreme pow')).toBeInTheDocument()

		await userEvent.clear(filter)
		await userEvent.type(filter, 'нет такого')

		expect(screen.getByText(texts.noModsMatch)).toBeInTheDocument()
		expect(screen.queryByText('Extreme pow')).not.toBeInTheDocument()
	})
})
