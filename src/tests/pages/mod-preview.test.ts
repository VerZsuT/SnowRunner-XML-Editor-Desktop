import { modPreview } from '@/api/mods'
import { invalidateModPreviews, loadModPreview } from '@/pages/lists/mod-preview'
import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('@/api/mods', () => ({ modPreview: vi.fn() }))

describe('loadModPreview', () => {
	beforeEach(() => {
		invalidateModPreviews()
		vi.mocked(modPreview).mockReset()
	})

	it('запрашивает картинку один раз на пару «мод/текстура»', async () => {
		vi.mocked(modPreview).mockResolvedValue('data:image/png;base64,AAAA')

		const first = loadModPreview('My_Mod', 'ShopImg')
		const second = loadModPreview('my_mod', 'shopimg')

		// Ключ кэша не зависит от регистра, поэтому второй вызов — тот же промис.
		expect(second).toBe(first)
		await expect(first).resolves.toBe('data:image/png;base64,AAAA')
		expect(modPreview).toHaveBeenCalledTimes(1)
		expect(modPreview).toHaveBeenCalledWith('My_Mod', 'ShopImg')
	})

	it('превращает ошибку команды в null', async () => {
		vi.mocked(modPreview).mockRejectedValue(new Error('нет файла'))

		await expect(loadModPreview('my_mod', 'icon')).resolves.toBeNull()
	})

	it('не повторяет команду после ошибки для той же карточки', async () => {
		vi.mocked(modPreview).mockRejectedValue(new Error('нет файла'))

		await expect(loadModPreview('my_mod', 'icon')).resolves.toBeNull()
		await expect(loadModPreview('my_mod', 'icon')).resolves.toBeNull()

		expect(modPreview).toHaveBeenCalledTimes(1)
	})

	it('читает картинку заново после сброса кэша', async () => {
		vi.mocked(modPreview)
			.mockResolvedValueOnce(null)
			.mockResolvedValueOnce('data:image/png;base64,BBBB')

		await expect(loadModPreview('my_mod', 'icon')).resolves.toBeNull()

		invalidateModPreviews()

		await expect(loadModPreview('my_mod', 'icon')).resolves.toBe('data:image/png;base64,BBBB')
		expect(modPreview).toHaveBeenCalledTimes(2)
	})
})
