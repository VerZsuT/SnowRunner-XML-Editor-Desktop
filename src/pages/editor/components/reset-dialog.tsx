import type { Locale } from '@/utilities/localization'
import { Button, Checkbox, Modal, Space, Typography } from 'antd'
import './reset-dialog.scss'

/** Области сброса в редакторе. */
export interface ResetScope {
	/** Значения основного документа. */
	main: boolean

	/** Все открытые связанные документы. */
	related: boolean

	/** Все устанавливаемые аддоны трака, включая неоткрытые. */
	addons: boolean

	/** Краны, прицепы и «Банан бандита». */
	actions: boolean
}

/** Параметры окна сброса. */
export interface ResetDialogProps {
	/** Окно открыто. */
	open: boolean

	/** Выбранные области сброса. */
	scope: ResetScope

	/** Есть открытые связанные документы. */
	hasRelated: boolean

	/** Документ — трак: действия можно сбросить. */
	hasActions: boolean

	/** Идёт сброс: кнопка подтверждения показывает загрузку. */
	busy: boolean

	/** Тексты экрана редактора. */
	texts: Locale['editor']

	/** Изменение выбранных областей. */
	onChange(scope: ResetScope): void

	/** Подтверждение сброса. */
	onConfirm(): void

	/** Отмена: ничего не сбрасывается. */
	onCancel(): void
}

/**
 * Окно сброса параметров с выбором областей.
 *
 * Сброс меняет только память: файлы записываются отдельной кнопкой сохранения.
 * Недоступные области остаются видимыми, но выключенными.
 */
export function ResetDialog({
	open,
	scope,
	hasRelated,
	hasActions,
	busy,
	texts,
	onChange,
	onConfirm,
	onCancel
}: ResetDialogProps) {
	function change(key: keyof ResetScope, value: boolean): void {
		onChange({ ...scope, [key]: value })
	}

	return (
		<Modal
			open={open}
			title={texts.resetTitle}
			width={520}
			centered
			closable={!busy}
			keyboard={!busy}
			destroyOnHidden
			mask={{ closable: false }}
			footer={(
				<Space>
					<Button disabled={busy} onClick={onCancel}>
						{texts.cancel}
					</Button>
					<Button type="primary" loading={busy} onClick={onConfirm}>
						{texts.resetDocument}
					</Button>
				</Space>
			)}
		>
			<div className="editor-reset-options">
				<Checkbox
					checked={scope.main}
					disabled={busy}
					onChange={event => change('main', event.target.checked)}
				>
					{texts.resetMain}
				</Checkbox>

				<Checkbox
					checked={scope.related}
					disabled={busy || !hasRelated}
					onChange={event => change('related', event.target.checked)}
				>
					{texts.resetRelated}
				</Checkbox>

				<div className="editor-reset-option">
					<Checkbox
						checked={scope.addons}
						disabled={busy}
						onChange={event => change('addons', event.target.checked)}
					>
						{texts.resetAddons}
					</Checkbox>
					<Typography.Text className="editor-reset-hint" type="secondary">
						{texts.resetAddonsHint}
					</Typography.Text>
				</div>

				<div className="editor-reset-option">
					<Checkbox
						checked={scope.actions}
						disabled={busy || !hasActions}
						onChange={event => change('actions', event.target.checked)}
					>
						{texts.resetActions}
					</Checkbox>
					<Typography.Text className="editor-reset-hint" type="secondary">
						{texts.resetActionsHint}
					</Typography.Text>
				</div>
			</div>

			<Typography.Text className="editor-reset-note" type="secondary">
				{texts.resetPartialMark}
			</Typography.Text>

			{busy && (
				<Typography.Text className="editor-reset-busy" type="secondary">
					{texts.resetAddonsBusy}
				</Typography.Text>
			)}
		</Modal>
	)
}
