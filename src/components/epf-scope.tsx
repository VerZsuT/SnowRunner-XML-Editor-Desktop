import type { EpfScope } from '@/api/bindings'
import type { Locale } from '@/utilities/localization'
import { Button, Checkbox, Modal, Space, Typography } from 'antd'
import './epf-scope.scss'

/** Параметры полей состава данных `.epf`. */
export interface EpfScopeFieldsProps {
	/** Выбранные разделы. */
	value: EpfScope

	/** Изменение выбранных разделов. */
	onChange(value: EpfScope): void

	/** Тексты раздела `epf`. */
	texts: Locale['epf']

	/** Идёт операция: галочки выключены. */
	disabled?: boolean
}

/**
 * Четыре галочки состава данных `.epf` с подсказками.
 *
 * Используется и пакетной модалкой, и одиночным диалогом. Состояние всегда
 * снаружи: по умолчанию все разделы включены, при повторном открытии родитель
 * сбрасывает выбор.
 */
export function EpfScopeFields({ value, onChange, texts, disabled = false }: EpfScopeFieldsProps) {
	function change(key: keyof EpfScope, checked: boolean): void {
		onChange({ ...value, [key]: checked })
	}

	return (
		<div className="epf-scope-options">
			<div className="epf-scope-option">
				<Checkbox
					checked={value.main}
					disabled={disabled}
					onChange={event => change('main', event.target.checked)}
				>
					{texts.main}
				</Checkbox>
				<Typography.Text className="epf-scope-hint" type="secondary">
					{texts.mainHint}
				</Typography.Text>
			</div>

			<div className="epf-scope-option">
				<Checkbox
					checked={value.related}
					disabled={disabled}
					onChange={event => change('related', event.target.checked)}
				>
					{texts.related}
				</Checkbox>
				<Typography.Text className="epf-scope-hint" type="secondary">
					{texts.relatedHint}
				</Typography.Text>
			</div>

			<div className="epf-scope-option">
				<Checkbox
					checked={value.addons}
					disabled={disabled}
					onChange={event => change('addons', event.target.checked)}
				>
					{texts.addons}
				</Checkbox>
				<Typography.Text className="epf-scope-hint" type="secondary">
					{texts.addonsHint}
				</Typography.Text>
			</div>

			<div className="epf-scope-option">
				<Checkbox
					checked={value.actions}
					disabled={disabled}
					onChange={event => change('actions', event.target.checked)}
				>
					{texts.actions}
				</Checkbox>
				<Typography.Text className="epf-scope-hint" type="secondary">
					{texts.actionsHint}
				</Typography.Text>
			</div>
		</div>
	)
}

/** Параметры диалога состава данных `.epf`. */
export interface EpfScopeDialogProps {
	/** Окно открыто. */
	open: boolean

	/** Заголовок: «Импорт параметров» или «Экспорт параметров». */
	title: string

	/** Тексты раздела `epf`. */
	texts: Locale['epf']

	/** Выбранные разделы. */
	scope: EpfScope

	/** Изменение выбранных разделов. */
	onScopeChange(scope: EpfScope): void

	/** Подпись кнопки подтверждения. */
	okText: string

	/** Подпись кнопки отмены. */
	cancelText: string

	/** Подтверждение: запускает импорт или экспорт. */
	onOk(): void

	/** Отмена: ничего не делается. */
	onCancel(): void
}

/**
 * Одиночный диалог состава данных перед импортом или экспортом `.epf`.
 *
 * Подтверждение недоступно, если сняты все четыре галочки: переносить нечего.
 */
export function EpfScopeDialog({
	open,
	title,
	texts,
	scope,
	onScopeChange,
	okText,
	cancelText,
	onOk,
	onCancel
}: EpfScopeDialogProps) {
	const empty = !scope.main && !scope.related && !scope.addons && !scope.actions

	return (
		<Modal
			open={open}
			title={title}
			width={480}
			centered
			onCancel={onCancel}
			footer={(
				<Space>
					<Button onClick={onCancel}>
						{cancelText}
					</Button>
					<Button type="primary" disabled={empty} onClick={onOk}>
						{okText}
					</Button>
				</Space>
			)}
		>
			<EpfScopeFields value={scope} onChange={onScopeChange} texts={texts} />

			{empty && (
				<Typography.Text className="epf-scope-note" type="danger">
					{texts.needChoice}
				</Typography.Text>
			)}
		</Modal>
	)
}
