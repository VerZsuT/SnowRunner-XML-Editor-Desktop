import type { Config, DocumentInfo, LegacyCandidateDto, PathsDto } from '@/api/bindings'
import { LegacyImportModal } from '@/components/legacy-import'
import { applyConfig, fromConfigDto, useConfig } from '@/config'
import { LOCALES } from '@/utilities/localization'
import { formatString } from '@/utilities/strings'
import { App as AntApp, Button, InputNumber, Modal, Select, Switch, Tooltip, Typography } from 'antd'
import { useEffect, useRef, useState } from 'react'
import type { SettingsClient } from './client'
import { settingsClient } from './client'
import './settings.scss'

/** Языки программы в порядке выбора. */
const LANGUAGES = [
	{ label: 'Русский', value: 'RU' },
	{ label: 'English', value: 'EN' },
	{ label: 'Deutsch', value: 'DE' },
	{ label: '中文', value: 'CH' }
]

/** Параметры окна настроек. */
export interface SettingsModalProps {
	/** Окно открыто. */
	open: boolean

	/** Закрывает окно. */
	onClose(): void

	/** Клиент команд: подменяется в тестах. */
	client?: SettingsClient
}

/**
 * Окно настроек: язык программы и переключатели, как в 1.4.0.
 *
 * Значения сохраняются сразу; язык применяется перезагрузкой окна,
 * потому что тексты остальных экранов фиксируются при загрузке.
 */
export function SettingsModal({ open, onClose, client = settingsClient }: SettingsModalProps) {
	const { message, modal } = AntApp.useApp()
	const ui = useConfig()
	// Тексты читаются из состояния: смена языка видна без перезагрузки окна.
	const texts = LOCALES[ui.lang].settings
	const aiTexts = LOCALES[ui.lang].ai
	const setupTexts = LOCALES[ui.lang].setup
	const legacyTexts = LOCALES[ui.lang].legacy
	const [config, setConfig] = useState<Config | null>(null)
	const [paths, setPaths] = useState<PathsDto | null>(null)
	const [legacyOpen, setLegacyOpen] = useState(false)
	const [legacyCandidates, setLegacyCandidates] = useState<LegacyCandidateDto[]>([])
	// Последняя сохранённая конфигурация и очередь записей: быстрые
	// переключения не должны затирать друг друга устаревшим снимком.
	const savedConfig = useRef<Config | null>(null)
	const saveQueue = useRef<Promise<unknown>>(Promise.resolve())

	useEffect(() => {
		if (!open) {
			return
		}

		let cancelled = false

		Promise.all([client.config(), client.paths()]).then(
			([nextConfig, nextPaths]) => {
				if (!cancelled) {
					savedConfig.current = nextConfig
					setConfig(nextConfig)
					setPaths(nextPaths)
				}
			},
			reason => {
				if (!cancelled) {
					message.error(toMessage(reason))
				}
			}
		)

		return () => {
			cancelled = true
		}
	}, [client, message, open])

	/** Сохраняет одно изменение; очередь не даёт потерять соседнюю правку. */
	function update(patch: Partial<Config>): Promise<boolean> {
		const run = saveQueue.current.then(async () => {
			const base = savedConfig.current

			if (!base) {
				return false
			}

			try {
				const saved = await client.saveConfig({ ...base, ...patch })

				savedConfig.current = saved
				setConfig(saved)
				applyConfig(fromConfigDto(saved))

				return true
			} catch (reason) {
				message.error(toMessage(reason))

				return false
			}
		})

		saveQueue.current = run.then(() => undefined, () => undefined)

		return run
	}

	async function changeLang(lang: string) {
		if (await update({ lang })) {
			client.reload()
		}
	}

	/** Открывает окно импорта 1.4.0: с несохранёнными документами сначала нужно сохранить их. */
	async function openLegacy() {
		try {
			if ((await client.dirty()).length > 0) {
				message.warning(legacyTexts.dirty)

				return
			}

			setLegacyCandidates(await client.scan())
			setLegacyOpen(true)
		} catch (reason) {
			message.error(toMessage(reason))
		}
	}

	/** Переключает MCP-сервер: смена флага применяется после перезапуска. */
	async function changeMcp(enabled: boolean) {
		if (!await update({ aiMcp: enabled })) {
			return
		}

		modal.confirm({
			title: aiTexts.restartTitle,
			content: aiTexts.restartText,
			okText: aiTexts.restartNow,
			cancelText: aiTexts.restartLater,
			onOk: () => client.restart()
		})
	}

	/**
	 * Включает запуск от администратора.
	 *
	 * Флаг сохраняется сразу; при включении без прав предлагается перезапуск,
	 * потому что текущий процесс остаётся без UAC. Отказ от UAC не отменяет
	 * настройку: следующий запуск снова попросит права. С несохранёнными
	 * документами перезапуск не предлагается: пользователь сохранит правки
	 * и перезапустит программу вручную, флаг уже действует со следующего запуска.
	 */
	async function changeAdmin(enabled: boolean) {
		if (!await update({ runAsAdmin: enabled })) {
			return
		}

		if (!enabled || await client.elevated().catch(() => false)) {
			return
		}

		let dirty: DocumentInfo[]

		try {
			dirty = await client.dirty()
		} catch (reason) {
			message.error(toMessage(reason))

			return
		}

		if (dirty.length > 0) {
			message.warning(texts.adminDirty)

			return
		}

		modal.confirm({
			title: texts.adminRestart,
			okText: texts.adminRestartNow,
			cancelText: texts.adminLater,
			onOk: async () => {
				try {
					if (!await client.relaunchAsAdmin()) {
						message.warning(texts.adminDeclined)

						return
					}

					await client.quit()
				} catch (reason) {
					message.error(toMessage(reason))
				}
			}
		})
	}

	function confirmMode(portable: boolean) {
		modal.confirm({
			title: setupTexts.modeConfirm,
			okText: portable ? setupTexts.modePortable : setupTexts.modeInstalled,
			cancelText: setupTexts.cancel,
			onOk: async () => {
				try {
					const result = await client.switchMode(portable)

					message.success(formatString(setupTexts.modeSwitched, String(result.copied)))
					modal.confirm({
						title: setupTexts.restartConfirm,
						okText: setupTexts.restart,
						cancelText: setupTexts.cancel,
						onOk: () => client.restart()
					})
				} catch (reason) {
					message.error(toMessage(reason))
				}
			}
		})
	}

	return (
		<>
			<Modal
				open={open}
				title={texts.title}
				width={420}
				onCancel={onClose}
				centered
				footer={(
					<Button type="primary" onClick={onClose}>
						Ok
					</Button>
				)}
			>
				{config && paths
					? (
						<div className="settings">
							<div className="settings-language">
								<Typography.Text>{texts.language}</Typography.Text>
								<Select
									value={config.lang}
									options={LANGUAGES}
									onChange={value => void changeLang(value)}
								/>
							</div>

							<Tooltip title={texts.backupLimitHint} placement="top">
								<div className="settings-language">
									<Typography.Text>{texts.backupLimit}</Typography.Text>
									<InputNumber
										min={1}
										max={20}
										value={config.backupLimit ?? 3}
										onChange={value => {
											if (typeof value === 'number') {
												void update({ backupLimit: Math.min(20, Math.max(1, value)) })
											}
										}}
									/>
								</div>
							</Tooltip>

							<div className="settings-checkboxes">
								<SwitchOption
									label={texts.updates}
									checked={config.checkUpdates ?? true}
									onChange={value => void update({ checkUpdates: value })}
								/>
								<SwitchOption
									label={texts.mods}
									checked={config.useMods ?? true}
									onChange={value => void update({ useMods: value })}
								/>
								<SwitchOption
									label={texts.advanced}
									checked={config.advancedMode ?? false}
									onChange={value => void update({ advancedMode: value })}
								/>
								<SwitchOption
									label={aiTexts.mcpSetting}
									hint={aiTexts.mcpHint}
									checked={config.aiMcp ?? false}
									onChange={value => void changeMcp(value)}
								/>
								<SwitchOption
									label={texts.portable}
									checked={paths.mode === 'portable'}
									disabled={paths.mode === 'dev'}
									onChange={value => confirmMode(value)}
								/>
								<SwitchOption
									label={texts.runAsAdmin}
									hint={texts.runAsAdminHint}
									checked={config.runAsAdmin ?? true}
									onChange={value => void changeAdmin(value)}
								/>
							</div>

							<Button className="settings-legacy" type="default" block onClick={() => void openLegacy()}>
								{legacyTexts.settingsButton}
							</Button>
						</div>
					)
					: null}
			</Modal>
			<LegacyImportModal
				open={legacyOpen}
				candidates={legacyCandidates}
				onClose={() => setLegacyOpen(false)}
			/>
		</>
	)
}

/** Переключатель с подписью; `hint` показывается подсказкой при наведении на строку. */
function SwitchOption({
	label,
	hint,
	checked,
	disabled,
	onChange
}: {
	label: string
	hint?: string
	checked: boolean
	disabled?: boolean
	onChange(value: boolean): void
}) {
	const option = (
		<div className="settings-option">
			<Switch size="small" checked={checked} disabled={disabled} onChange={onChange} />
			<Typography.Text className="settings-label">{label}</Typography.Text>
		</div>
	)

	return hint ? <Tooltip title={hint} placement="top">{option}</Tooltip> : option
}

/** Текст ошибки. */
function toMessage(reason: unknown): string {
	return reason instanceof Error ? reason.message : String(reason)
}
