import type { LegacyCandidateDto, LegacyReportDto, LegacySkipDto } from '@/api/bindings'
import { errorMessage } from '@/api/errors'
import { useConfig } from '@/config'
import { LOCALES } from '@/utilities/localization'
import { formatString } from '@/utilities/strings'
import { open } from '@tauri-apps/plugin-dialog'
import type { CollapseProps } from 'antd'
import { Alert, App as AntApp, Button, Collapse, Empty, Modal, Radio, Space, Tag, Typography } from 'antd'
import type { ReactNode } from 'react'
import { useState } from 'react'
import type { LegacyImportClient } from './client'
import { legacyImportClient } from './client'
import './legacy-import.scss'

/** Параметры окна импорта данных 1.4.0. */
export interface LegacyImportModalProps {
	/** Окно открыто. */
	open: boolean

	/** Кандидаты из стартового сканирования; пустой список — показать «не найдено». */
	candidates: LegacyCandidateDto[]

	/** Закрыть без импорта. */
	onClose(): void

	/** Клиент команд: подменяется в тестах. */
	client?: LegacyImportClient
}

/**
 * Окно импорта данных 1.4.0.
 *
 * Показывает найденные каталоги, позволяет выбрать папку вручную, переносит
 * настройки, списки, моды и бэкапы и показывает отчёт. Архив не распаковывается:
 * после перезагрузки окна распаковка идёт обычным путём первоначальной настройки.
 */
export function LegacyImportModal({ open, candidates, onClose, client = legacyImportClient }: LegacyImportModalProps) {
	if (!open) {
		return null
	}

	return <LegacyImportDialog candidates={candidates} onClose={onClose} client={client} />
}

/** Открытое окно импорта: состояние сбрасывается повторным монтированием. */
function LegacyImportDialog({
	candidates,
	onClose,
	client
}: {
	candidates: LegacyCandidateDto[]
	onClose(): void
	client: LegacyImportClient
}) {
	const { message } = AntApp.useApp()
	const ui = useConfig()
	const texts = LOCALES[ui.lang].legacy
	const editorTexts = LOCALES[ui.lang].editor
	const [list, setList] = useState(candidates)
	const [selected, setSelected] = useState<string | null>(candidates[0]?.path ?? null)
	const [report, setReport] = useState<LegacyReportDto | null>(null)
	const [importing, setImporting] = useState(false)
	const [choosing, setChoosing] = useState(false)

	/** Подпись вида кандидата. */
	function kindText(kind: LegacyCandidateDto['kind']): string {
		if (kind === 'installed') {
			return texts.installedKind
		}

		if (kind === 'portable') {
			return texts.portableKind
		}

		return texts.manualKind
	}

	/** Выбирает папку 1.4.0 вручную и проверяет её. */
	async function chooseFolder() {
		const folder = await open({ multiple: false, directory: true })

		if (typeof folder !== 'string') {
			return
		}

		setChoosing(true)

		try {
			const candidate = await client.probe(folder)

			if (!candidate) {
				message.error(texts.notFound)

				return
			}

			setList(previous => previous.some(item => item.path === candidate.path) ? previous : [...previous, candidate])
			setSelected(candidate.path)
		} catch (reason) {
			message.error(errorMessage(reason))
		} finally {
			setChoosing(false)
		}
	}

	/** Переносит данные выбранного каталога и показывает отчёт. */
	async function runImport() {
		if (!selected || importing) {
			return
		}

		setImporting(true)

		try {
			setReport(await client.import(selected))
		} catch (reason) {
			message.error(errorMessage(reason))
		} finally {
			setImporting(false)
		}
	}

	/** Перезагружает окно: списки и конфигурация применяются к смонтированным экранам. */
	function reload() {
		client.reload()
		onClose()
	}

	/** Закрытие крестиком: после отчёта оно ведёт к перезагрузке, как и кнопка. */
	function cancel() {
		if (report) {
			reload()

			return
		}

		onClose()
	}

	const footer = report
		? <Button type="primary" onClick={reload}>{texts.reload}</Button>
		: (
			<Space>
				<Button
					type="primary"
					loading={importing}
					disabled={!selected || choosing}
					onClick={() => void runImport()}
				>
					{texts.import}
				</Button>
				<Button loading={choosing} disabled={importing} onClick={() => void chooseFolder()}>
					{texts.chooseFolder}
				</Button>
				<Button disabled={importing} onClick={onClose}>{texts.later}</Button>
			</Space>
		)

	let content: ReactNode

	if (report) {
		content = (
			<div className="legacy-import legacy-import-report">
				<Typography.Text strong>
					{formatString(texts.copied, String(report.favorites), String(report.edited), String(report.mods))}
				</Typography.Text>
				{report.backups.length > 0 && (
					<>
						<Typography.Text>
							{formatString(texts.backupsCopied, String(report.backups.length))}
						</Typography.Text>
						<ul className="legacy-import-files">
							{report.backups.map((name: string) => <li key={name}>{name}</li>)}
						</ul>
					</>
				)}
				{report.previousInitial && <Typography.Text>{texts.previousCopied}</Typography.Text>}
				<Alert
					type={report.config ? 'success' : 'info'}
					showIcon
					title={report.config ? texts.configApplied : texts.configKept}
				/>
				{(report.skipped.length > 0 || report.errors.length > 0) && (
					<Collapse className="legacy-import-collapse" items={problems(report, texts)} />
				)}
				<Alert type="warning" showIcon title={texts.reloadHint} />
				<Alert type="info" showIcon title={texts.modsHint} />
				<Alert type="warning" showIcon title={texts.uninstall} />
			</div>
		)
	} else {
		content = (
			<div className="legacy-import">
				<Alert type="info" showIcon title={texts.found} description={texts.hint} />
				{list.length === 0
					? <Empty className="legacy-import-empty" description={texts.notFound} />
					: (
						<Radio.Group
							className="legacy-import-list"
							value={selected}
							onChange={event => setSelected(event.target.value as string)}
						>
							{list.map(candidate => (
								<div
									key={candidate.path}
									className={candidate.path === selected ? 'legacy-import-candidate legacy-import-candidate-selected' : 'legacy-import-candidate'}
								>
									<Radio value={candidate.path}>
										<div className="legacy-import-candidate-body">
											<div className="legacy-import-path">{candidate.path}</div>
											<div className="legacy-import-meta">
												<Tag>{kindText(candidate.kind)}</Tag>
												<span>{counts(candidate, texts)}</span>
											</div>
											<div className="legacy-import-meta">{backups(candidate, texts, editorTexts)}</div>
											<div className="legacy-import-meta">{initialPath(candidate, texts)}</div>
										</div>
									</Radio>
								</div>
							))}
						</Radio.Group>
					)}
				{importing && <Typography.Text type="secondary">{texts.importing}</Typography.Text>}
			</div>
		)
	}

	return (
		<Modal
			open
			title={report ? texts.done : texts.title}
			width={620}
			centered
			closable={!importing}
			keyboard={!importing}
			mask={{ closable: false }}
			onCancel={cancel}
			footer={footer}
		>
			{content}
		</Modal>
	)
}

/** Цифры кандидата: избранное, изменённые и моды. */
function counts(candidate: LegacyCandidateDto, texts: LegacyTexts): string {
	return `${texts.favorites} ${candidate.favorites} · ${texts.edited} ${candidate.edited} · ${texts.mods} ${candidate.mods}`
}

/** Наличие бэкапа и копии предыдущей распаковки. */
function backups(candidate: LegacyCandidateDto, texts: LegacyTexts, editor: { yes: string, no: string }): string {
	const yes = candidate.backupInitial ? editor.yes : editor.no
	const previous = candidate.previousInitial ? editor.yes : editor.no

	return `${texts.backup}: ${yes} · ${texts.previousInitial}: ${previous}`
}

/** Путь к игре из настроек 1.4.0. */
function initialPath(candidate: LegacyCandidateDto, texts: LegacyTexts): string {
	if (!candidate.initialPath) {
		return `${texts.initialPath}: ${texts.initialPathMissing}`
	}

	const missing = candidate.initialPathExists ? '' : ` (${texts.initialPathMissing})`

	return `${texts.initialPath}: ${candidate.initialPath}${missing}`
}

/** Свёрнутые списки пропущенного и ошибок отчёта. */
function problems(report: LegacyReportDto, texts: LegacyTexts): CollapseProps['items'] {
	const items: CollapseProps['items'] = []

	if (report.skipped.length > 0) {
		items.push({ key: 'skipped', label: texts.skipped, children: <ProblemList items={report.skipped} /> })
	}

	if (report.errors.length > 0) {
		items.push({ key: 'errors', label: texts.errors, children: <ProblemList items={report.errors} /> })
	}

	return items
}

/** Список пропущенных пунктов и ошибок. */
function ProblemList({ items }: { items: LegacySkipDto[] }) {
	return (
		<ul className="legacy-import-problems">
			{items.map(item => <li key={`${item.item}: ${item.reason}`}>{item.item}: {item.reason}</li>)}
		</ul>
	)
}

/** Тексты группы legacy: тип берётся из эталонной локализации. */
type LegacyTexts = (typeof LOCALES)[keyof typeof LOCALES]['legacy']
