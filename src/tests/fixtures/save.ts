/**
 * Ожидание конца сценария сохранения в тестах редактора.
 *
 * После ответа `saveAll` окно сохранения живёт не меньше `SAVE_MODAL_MIN_MS`
 * (см. `pages/editor/utilities.ts`), и только затем снимаются флаги. Если тест
 * заканчивается раньше, таймер срабатывает уже после teardown jsdom: обновление
 * состояния падает с `window is not defined`, и Vitest считает прогон упавшим,
 * хотя все проверки прошли.
 */

import { screen, waitFor } from '@testing-library/react'
import { expect } from 'vitest'

/** Ждёт, пока окно «Сборка архива…» исчезнет: сохранение завершено. */
export async function waitSaveFinished(): Promise<void> {
	await waitFor(() => {
		expect(screen.queryByText('Сборка архива…')).not.toBeInTheDocument()
	})
}
