import type { OperationProgress } from '@/api/operations'
import { describeProgress } from '@/api/operations'
import { OperationProgressModal } from '@/components/operation-progress'
import { Lang, LOCALES } from '@/utilities/localization'
import { App as AntApp } from 'antd'
import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'

/** Тексты операций русского интерфейса. */
const texts = LOCALES[Lang.ru].operations

/** Прогресс операции с подставными значениями. */
function progress(overrides: Partial<OperationProgress> = {}): OperationProgress {
	return {
		operation: 'unpack',
		current: 1,
		total: 2,
		file: null,
		...overrides
	}
}

describe('describeProgress', () => {
	it('показывает счётчик, имя файла и неизвестный объём', () => {
		expect(describeProgress(progress({ current: 3, total: 10 }), texts)).toBe('3 из 10')
		expect(describeProgress(progress({ current: 1, total: 2, file: 'a.xml' }), texts))
			.toBe('1 из 2: a.xml')
		expect(describeProgress(progress({ current: 0, total: 0, file: null }), texts))
			.toBe(texts.archive)
		expect(describeProgress(progress({ current: 0, total: 0, file: 'a.xml' }), texts))
			.toBe('a.xml')
	})
})

describe('OperationProgressModal', () => {
	it('показывает проценты при известном объёме', () => {
		render(
			<AntApp>
				<OperationProgressModal
					open
					title="Распаковка"
					progress={progress({ current: 5, total: 10 })}
					cancellable
					cancelText="Отмена"
					onCancel={() => {}}
				/>
			</AntApp>
		)

		expect(screen.getByText('50%')).toBeInTheDocument()
	})

	it('показывает «Сборка архива…» при неизвестном объёме', () => {
		render(
			<AntApp>
				<OperationProgressModal
					open
					title="Сохранение"
					progress={progress({ current: 0, total: 0 })}
					cancellable={false}
					cancelText="Отмена"
					onCancel={() => {}}
					text={texts.archive}
				/>
			</AntApp>
		)

		expect(screen.getByText(texts.archive)).toBeInTheDocument()
	})

	it('скрывает отмену у неотменяемой операции', () => {
		render(
			<AntApp>
				<OperationProgressModal
					open
					title="Обновление"
					progress={progress({ current: 1, total: 2 })}
					cancellable={false}
					cancelText="Отмена"
					onCancel={() => {}}
				/>
			</AntApp>
		)

		expect(screen.queryByRole('button', { name: 'Отмена' })).not.toBeInTheDocument()
	})

	it('не показывает отмену до первого счётчика', () => {
		render(
			<AntApp>
				<OperationProgressModal
					open
					title="Распаковка"
					progress={progress({ current: 0, total: 0 })}
					cancellable
					cancelText="Отмена"
					onCancel={() => {}}
				/>
			</AntApp>
		)

		expect(screen.queryByRole('button', { name: 'Отмена' })).not.toBeInTheDocument()
	})

	it('вызывает отмену один раз', async () => {
		const onCancel = vi.fn()
		const user = userEvent.setup()

		render(
			<AntApp>
				<OperationProgressModal
					open
					title="Распаковка"
					progress={progress({ current: 1, total: 2 })}
					cancellable
					cancelText="Отмена"
					onCancel={onCancel}
				/>
			</AntApp>
		)

		await user.click(screen.getByRole('button', { name: 'Отмена' }))

		expect(onCancel).toHaveBeenCalledTimes(1)
	})
})
