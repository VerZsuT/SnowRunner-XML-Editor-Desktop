import type { BackupDto } from '@/api/archive'
import { CommandFailure } from '@/api/invoke'
import { BackupsModal } from '@/components/backups'
import type { BackupsClient } from '@/components/backups'
import { registerConfig } from '@/config'
import { App as AntApp } from 'antd'
import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

/** Путь к архиву игры. */
const ARCHIVE = 'D:/Games/initial.pak'

/** Копия архива. */
function copy(overrides: Partial<BackupDto> = {}): BackupDto {
	return {
		name: 'initial_2026-11-29_15-30-02.pak',
		size: 1024 * 1024,
		modifiedMs: Date.UTC(2026, 10, 29, 12, 30, 2),
		dated: true,
		...overrides
	}
}

/** Клиент окна копий. */
function client(overrides: Partial<BackupsClient> = {}): BackupsClient {
	return {
		list: vi.fn(async () => [copy()]),
		restore: vi.fn(async () => ({ name: copy().name, files: 3, bytes: 10, durationMs: 5 })),
		reload: vi.fn(),
		...overrides
	}
}

/** Рисует окно копий. */
function draw(fake: BackupsClient, overrides: { archivePath?: string | null, onClose?(): void } = {}) {
	const onClose = overrides.onClose ?? vi.fn()

	render(
		<AntApp>
			<BackupsModal
				open
				archivePath={overrides.archivePath === undefined ? ARCHIVE : overrides.archivePath}
				onClose={onClose}
				client={fake}
			/>
		</AntApp>
	)

	return { onClose }
}

describe('BackupsModal', () => {
	beforeEach(() => {
		registerConfig()
	})

	it('показывает список копий с датой и размером', async () => {
		const fake = client({
			list: vi.fn(async () => [
				copy(),
				copy({ name: 'initial.pak', dated: false })
			])
		})

		draw(fake)

		expect(await screen.findByText('initial_2026-11-29_15-30-02.pak')).toBeInTheDocument()
		expect(screen.getByText('initial.pak')).toBeInTheDocument()
		expect(screen.getByText('1.4.0')).toBeInTheDocument()
		expect(screen.getAllByText(/Размер: /).length).toBeGreaterThan(0)
	})

	it('показывает пустой список', async () => {
		draw(client({ list: vi.fn(async () => []) }))

		expect(await screen.findByText('Копий архива нет')).toBeInTheDocument()
	})

	it('восстанавливает выбранную копию и перезагружает окно', async () => {
		const fake = client()
		const { onClose } = draw(fake)
		const user = userEvent.setup()

		await user.click(await screen.findByText(copy().name))
		await user.click(screen.getByRole('button', { name: 'Восстановить' }))

		const dialog = await confirmDialog()

		await user.click(dialog.querySelector('.ant-btn-primary') as HTMLElement)

		await waitFor(() => expect(fake.restore).toHaveBeenCalledWith(ARCHIVE, copy().name))
		expect(await screen.findByText('Восстановлено файлов: 3')).toBeInTheDocument()
		expect(onClose).toHaveBeenCalled()
		expect(fake.reload).toHaveBeenCalled()
	})

	it('не восстанавливает без выбора и без пути к архиву', async () => {
		const fake = client()

		draw(fake, { archivePath: null })

		await screen.findByText(copy().name)

		expect(screen.getByRole('button', { name: 'Восстановить' })).toBeDisabled()
	})

	it('показывает конфликт несохранённых документов', async () => {
		const restore = vi.fn(async () => {
			throw new CommandFailure({ code: 'conflict', message: 'занято', path: null })
		})
		const fake = client({ restore })
		draw(fake)
		const user = userEvent.setup()

		await user.click(await screen.findByText(copy().name))
		await user.click(screen.getByRole('button', { name: 'Восстановить' }))

		const dialog = await confirmDialog()

		await user.click(dialog.querySelector('.ant-btn-primary') as HTMLElement)

		expect(await screen.findByText('Сначала сохраните правки открытых документов'))
			.toBeInTheDocument()
		expect(fake.reload).not.toHaveBeenCalled()
	})
})

/** Окно подтверждения antd: ищем по классу, чтобы не путать с окном копий. */
async function confirmDialog(): Promise<HTMLElement> {
	return waitFor(() => {
		const node = globalThis.document.querySelector('.ant-modal-confirm')

		if (!node) {
			throw new Error('нет окна подтверждения')
		}

		return node as HTMLElement
	})
}