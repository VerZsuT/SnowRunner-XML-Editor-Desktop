import type { Config, LegacyCandidateDto, LegacyReportDto } from '@/api/bindings'
import type { LegacyImportClient } from '@/components/legacy-import'
import { LegacyImportModal } from '@/components/legacy-import'
import { registerConfig } from '@/config'
import { WelcomePage } from '@/pages/welcome'
import type { WelcomeClient } from '@/pages/welcome/client'
import { open } from '@tauri-apps/plugin-dialog'
import { App as AntApp } from 'antd'
import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { useState } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('@tauri-apps/plugin-dialog', () => ({
	open: vi.fn()
}))

/** Каталог данных 1.4.0. */
const PATH = 'C:/Program Files/SnowRunnerXMLEditor/resources/app'

/** Путь к архиву игры из настроек 1.4.0. */
const ARCHIVE = 'D:/Games/SnowRunner/en_us/preload/paks/client/initial.pak'

/** Кандидат с подставными значениями. */
function candidate(overrides: Partial<LegacyCandidateDto> = {}): LegacyCandidateDto {
	return {
		path: PATH,
		installRoot: 'C:/Program Files/SnowRunnerXMLEditor',
		kind: 'installed',
		lang: 'RU',
		initialPath: ARCHIVE,
		initialPathExists: true,
		favorites: 3,
		edited: 2,
		mods: 1,
		backupInitial: true,
		backupDated: 2,
		previousInitial: true,
		...overrides
	}
}

/** Отчёт с подставными значениями. */
function report(overrides: Partial<LegacyReportDto> = {}): LegacyReportDto {
	return {
		config: true,
		favorites: 3,
		edited: 2,
		mods: 1,
		backups: ['initial.pak', 'initial_2026-01-01_10-00-00.pak'],
		previousInitial: true,
		skipped: [],
		errors: [],
		initialPath: ARCHIVE,
		initialPathExists: true,
		cancelled: false,
		...overrides
	}
}

/** Клиент с подставными ответами. */
function client(overrides: Partial<LegacyImportClient> = {}): LegacyImportClient {
	return {
		scan: vi.fn(async () => [candidate()]),
		probe: vi.fn(async () => null),
		import: vi.fn(async () => report()),
		reload: vi.fn(),
		...overrides
	}
}

/** Отрисовка окна в контексте antd. */
function draw(
	fake: LegacyImportClient,
	candidates: LegacyCandidateDto[] = [candidate()],
	onClose: () => void = vi.fn()
) {
	render(
		<AntApp>
			<LegacyImportModal open candidates={candidates} onClose={onClose} client={fake} />
		</AntApp>
	)

	return onClose
}

describe('LegacyImportModal', () => {
	beforeEach(() => {
		registerConfig()
		vi.mocked(open).mockReset()
	})

	it('показывает найденные кандидаты с цифрами и путём к архиву', async () => {
		draw(client())

		expect(await screen.findByText('Найдены данные 1.4.0')).toBeInTheDocument()
		expect(screen.getByText(PATH)).toBeInTheDocument()
		expect(screen.getByText('установленная версия')).toBeInTheDocument()
		expect(screen.getByText('Избранное 3 · Изменённые 2 · Моды 1')).toBeInTheDocument()
		expect(screen.getByText('Бэкап initial.pak: Да · Копия предыдущей распаковки: Да')).toBeInTheDocument()
		expect(screen.getByText(`Путь к игре: ${ARCHIVE}`)).toBeInTheDocument()
	})

	it('сообщает, если данные 1.4.0 не найдены', async () => {
		draw(client({ scan: vi.fn(async () => []) }), [])

		expect(await screen.findByText('Данные 1.4.0 не найдены')).toBeInTheDocument()
		expect(screen.getByRole('button', { name: 'Выбрать папку вручную' })).toBeInTheDocument()
		expect(screen.getByRole('button', { name: 'Перенести' })).toBeDisabled()
	})

	it('добавляет кандидата, выбранного вручную', async () => {
		const found = candidate({ path: 'D:/Portable/SnowRunnerXMLEditor/resources/app', kind: 'manual' })
		const fake = client({ probe: vi.fn(async () => found) })

		vi.mocked(open).mockResolvedValue('D:/Portable')
		draw(fake)
		await userEvent.click(screen.getByRole('button', { name: 'Выбрать папку вручную' }))

		await waitFor(() => expect(fake.probe).toHaveBeenCalledWith('D:/Portable'))
		expect(await screen.findByText('D:/Portable/SnowRunnerXMLEditor/resources/app')).toBeInTheDocument()
		expect(screen.getByText('выбрано вручную')).toBeInTheDocument()
	})

	it('сообщает, если в выбранной папке нет данных 1.4.0', async () => {
		const fake = client()

		vi.mocked(open).mockResolvedValue('D:/Empty')
		draw(fake)
		await userEvent.click(screen.getByRole('button', { name: 'Выбрать папку вручную' }))

		expect(await screen.findByText('Данные 1.4.0 не найдены')).toBeInTheDocument()
		expect(fake.import).not.toHaveBeenCalled()
	})

	it('переносит данные и показывает отчёт', async () => {
		const fake = client({
			import: vi.fn(async () => report({
				skipped: [{ item: 'initial.pak', reason: 'уже есть' }],
				errors: [{ item: 'mods.json', reason: 'некорректный файл' }]
			}))
		})

		draw(fake)
		await userEvent.click(screen.getByRole('button', { name: 'Перенести' }))

		expect(fake.import).toHaveBeenCalledWith(PATH)
		expect(await screen.findByText('Перенос завершён')).toBeInTheDocument()
		expect(screen.getByText('Скопировано: избранное 3, изменённые 2, моды 1')).toBeInTheDocument()
		expect(screen.getByText('Скопировано бэкапов: 2')).toBeInTheDocument()
		expect(screen.getByText('initial_2026-01-01_10-00-00.pak')).toBeInTheDocument()
		expect(screen.getByText('Копия previous_initial перенесена')).toBeInTheDocument()
		expect(screen.getByText('Настройки, язык и путь к игре перенесены')).toBeInTheDocument()
		expect(screen.getByText('Пропущено')).toBeInTheDocument()
		expect(screen.getByText('Ошибки')).toBeInTheDocument()
		expect(screen.getByText('Списки обновятся после перезагрузки окна')).toBeInTheDocument()
	})

	it('показывает, что настройки не тронуты в настроенной программе', async () => {
		draw(client({ import: vi.fn(async () => report({ config: false })) }))
		await userEvent.click(screen.getByRole('button', { name: 'Перенести' }))

		expect(await screen.findByText('Программа уже настроена: настройки не тронуты')).toBeInTheDocument()
	})

	it('перезагружает окно по кнопке отчёта', async () => {
		const onClose = vi.fn()
		const fake = client()

		draw(fake, [candidate()], onClose)
		await userEvent.click(screen.getByRole('button', { name: 'Перенести' }))
		await userEvent.click(await screen.findByRole('button', { name: 'Перезагрузить' }))

		expect(fake.reload).toHaveBeenCalled()
		expect(onClose).toHaveBeenCalled()
	})

	it('перезагружает окно при закрытии отчёта крестиком', async () => {
		const fake = client()

		draw(fake)
		await userEvent.click(screen.getByRole('button', { name: 'Перенести' }))
		await userEvent.click(await screen.findByRole('button', { name: 'Close' }))

		expect(fake.reload).toHaveBeenCalled()
	})

	it('не переносит данные по кнопке «Позже» и не мешает шагам настройки', async () => {
		const fake = client()

		/** Экран настройки и окно импорта одновременно, как в app.tsx. */
		function Host() {
			const [visible, setVisible] = useState(true)

			return (
				<AntApp>
					<WelcomePage client={welcome()} />
					<LegacyImportModal
						open={visible}
						candidates={[candidate()]}
						onClose={() => setVisible(false)}
						client={fake}
					/>
				</AntApp>
			)
		}

		render(<Host />)
		await userEvent.click(await screen.findByRole('button', { name: 'Позже' }))

		expect(screen.queryByText('Найдены данные 1.4.0')).not.toBeInTheDocument()
		expect(fake.import).not.toHaveBeenCalled()

		await userEvent.click(await screen.findByRole('button', { name: 'Дальше' }))

		expect(screen.getByRole('button', { name: /Папка с игрой/ })).toBeInTheDocument()
	})
})

/** Конфигурация интерфейса для экрана настройки. */
function config(): Config {
	return {
		version: '2.0.0',
		lang: 'RU',
		buildType: 'prod',
		initialPath: null,
		checkUpdates: true,
		useMods: true,
		openWhatsNew: false,
		advancedMode: false
	}
}

/** Клиент экрана настройки: в этом тесте нужен только переход по шагам. */
function welcome(): WelcomeClient {
	return {
		config: vi.fn(async () => config()),
		saveConfig: vi.fn(async (next: Config) => next),
		findInitial: vi.fn(async () => null),
		backup: vi.fn(async () => 'C:/data/backups/initial.pak'),
		unpack: vi.fn(async () => ({ files: 1, bytes: 0, durationMs: 0, leftover: null, cancelled: false })),
		reload: vi.fn()
	}
}
