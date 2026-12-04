import type * as AddonsApi from '@/api/addons'
import type { AddonFile } from '@/api/bindings'
import { registerConfig } from '@/config'
import { AddonsContent } from '@/pages/editor/components/addons'
import { App as AntApp } from 'antd'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

const mocks = vi.hoisted(() => ({ loadAddons: vi.fn() }))

vi.mock('@/api/addons', async importOriginal => {
	const actual = await importOriginal<typeof AddonsApi>()

	return { ...actual, loadAddons: mocks.loadAddons }
})

/** Аддон с минимальными полями. */
function addon(name: string, installed: boolean): AddonFile {
	return {
		name,
		path: `D:\\data\\${name}.xml`,
		archiveName: `[media]\\classes\\trucks\\addons\\${name}.xml`,
		uiName: null,
		installType: installed ? 'FrameAddon' : null,
		tuning: false,
		installed,
		dlc: null,
		modName: null
	}
}

describe('AddonsContent', () => {
	beforeEach(() => {
		registerConfig()
		mocks.loadAddons.mockReset()
	})

	it('загружает аддоны трака и открывает установленный', async () => {
		const installed = addon('b', true)
		const onOpen = vi.fn(async () => {})

		mocks.loadAddons.mockResolvedValue([addon('a', false), installed])

		render(
			<AntApp>
				<AddonsContent
					truckName="ank_mk38"
					modName="my_mod"
					docs={[]}
					gameTexts={null}
					onOpen={onOpen}
					reloadKey=""
				/>
			</AntApp>
		)

		fireEvent.click(screen.getByRole('button', { name: 'Загрузить аддоны' }))

		await waitFor(() => expect(mocks.loadAddons).toHaveBeenCalledWith('ank_mk38', 'my_mod'))
		await waitFor(() => expect(onOpen).toHaveBeenCalledWith(installed))
		expect(screen.getByText('Установленные')).toBeInTheDocument()
	})

	it('показывает в списке только устанавливаемые аддоны', async () => {
		const installed = addon('b', true)
		const onOpen = vi.fn(async () => {})

		mocks.loadAddons.mockResolvedValue([addon('a', false), installed])

		render(
			<AntApp>
				<AddonsContent
					truckName="ank_mk38"
					modName={null}
					docs={[]}
					gameTexts={null}
					onOpen={onOpen}
					reloadKey=""
				/>
			</AntApp>
		)

		fireEvent.click(screen.getByRole('button', { name: 'Загрузить аддоны' }))
		await waitFor(() => expect(onOpen).toHaveBeenCalledWith(installed))

		await userEvent.click(screen.getByRole('combobox'))

		expect((await screen.findAllByTitle('b')).length).toBeGreaterThan(0)
		expect(screen.queryAllByTitle('a')).toHaveLength(0)
	})

	it('показывает полосу прогресса, пока грузятся аддоны', async () => {
		let finish: ((value: AddonFile[]) => void) | undefined

		mocks.loadAddons.mockReturnValue(new Promise<AddonFile[]>(resolve => {
			finish = resolve
		}))

		render(
			<AntApp>
				<AddonsContent
					truckName="ank_mk38"
					modName={null}
					docs={[]}
					gameTexts={null}
					onOpen={vi.fn(async () => {})}
					reloadKey=""
				/>
			</AntApp>
		)

		fireEvent.click(screen.getByRole('button', { name: 'Загрузить аддоны' }))

		expect(screen.getByRole('progressbar')).toBeInTheDocument()

		finish?.([])
		await waitFor(() => expect(screen.queryByRole('progressbar')).not.toBeInTheDocument())
	})

	it('показывает noAddons и не открывает аддон, если устанавливаемых нет', async () => {
		const onOpen = vi.fn(async () => {})

		mocks.loadAddons.mockResolvedValue([addon('a', false)])

		render(
			<AntApp>
				<AddonsContent
					truckName="ank_mk38"
					modName={null}
					docs={[]}
					gameTexts={null}
					onOpen={onOpen}
					reloadKey=""
				/>
			</AntApp>
		)

		fireEvent.click(screen.getByRole('button', { name: 'Загрузить аддоны' }))

		expect(await screen.findByText('Аддоны не найдены')).toBeInTheDocument()
		expect(onOpen).not.toHaveBeenCalled()
	})

	it('перечитывает список при изменении сокетов аддонов', async () => {
		const onOpen = vi.fn(async () => {})

		mocks.loadAddons.mockResolvedValue([addon('a', true)])

		const view = render(
			<AntApp>
				<AddonsContent
					truckName="ank_mk38"
					modName={null}
					docs={[]}
					gameTexts={null}
					onOpen={onOpen}
					reloadKey="socket-a"
				/>
			</AntApp>
		)

		fireEvent.click(screen.getByRole('button', { name: 'Загрузить аддоны' }))
		await waitFor(() => expect(mocks.loadAddons).toHaveBeenCalledTimes(1))

		view.rerender(
			<AntApp>
				<AddonsContent
					truckName="ank_mk38"
					modName={null}
					docs={[]}
					gameTexts={null}
					onOpen={onOpen}
					reloadKey="socket-b"
				/>
			</AntApp>
		)

		await waitFor(() => expect(mocks.loadAddons).toHaveBeenCalledTimes(2))
	})
})
