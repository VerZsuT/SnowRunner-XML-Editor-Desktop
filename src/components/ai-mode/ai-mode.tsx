import type { AiCallDto } from '@/api/ai'
import type { Locale } from '@/utilities/localization'
import { useArchiveGuard } from '@/components/archive-guard'
import { useOperationProgress } from '@/components/operation-progress'
import { useConfig } from '@/config'
import { LOCALES } from '@/utilities/localization'
import { formatString } from '@/utilities/strings'
import { LockOutlined } from '@ant-design/icons'
import {
	Alert,
	Button,
	Card,
	Checkbox,
	Modal,
	Space,
	Table,
	Tabs,
	Typography
} from 'antd'
import type { TableProps } from 'antd'
import { useState } from 'react'
import { clientConfigs } from './clients'
import { useAiMode } from './context'
import './ai-mode.scss'

/**
 * Время `ЧЧ:ММ` из RFC 3339.
 *
 * Некорректная или пустая дата возвращается как есть: интерфейс не должен
 * падать из-за неожиданного значения из ядра.
 */
export function formatTime(at: string | null): string {
	if (!at) {
		return '—'
	}

	const date = new Date(at)

	if (Number.isNaN(date.getTime())) {
		return at
	}

	const hours = String(date.getHours()).padStart(2, '0')
	const minutes = String(date.getMinutes()).padStart(2, '0')

	return `${hours}:${minutes}`
}

/** Колонки журнала вызовов. */
function callColumns(texts: Locale['ai']): TableProps<AiCallDto>['columns'] {
	return [
		{
			title: texts.callTime,
			dataIndex: 'at',
			width: 80,
			render: (at: string) => <span title={at}>{formatTime(at)}</span>
		},
		{
			title: texts.callTool,
			dataIndex: 'tool',
			width: 200
		},
		{
			title: texts.callTarget,
			dataIndex: 'target',
			render: (target: string | null) => target ?? '—'
		},
		{
			title: texts.callResult,
			dataIndex: 'ok',
			width: 180,
			render: (ok: boolean, call) => (ok
				? texts.callOk
				: formatString(texts.callFailed, call.code ?? ''))
		},
		{
			title: texts.callDuration,
			dataIndex: 'ms',
			width: 110,
			render: (ms: number) => `${ms} ms`
		}
	]
}

/** Карточка статуса: MCP, режим AI, клиенты и кнопки входа/выхода. */
function StatusCard() {
	const ai = useAiMode()
	const config = useConfig()
	const texts = LOCALES[config.lang].ai
	const status = ai.status
	const open = status?.openDocuments.length ?? 0
	const mcpEnabled = status?.mcpEnabled ?? true

	let state = texts.readOnly

	if (status === null) {
		state = '…'
	} else if (!mcpEnabled) {
		state = texts.mcpOff
	} else if (status.active) {
		state = formatString(texts.writeSince, formatTime(status.since))
	}

	return (
		<Card size="small" title={texts.statusTitle} className="ai-mode-card">
			<div className="ai-mode-status">
				<Typography.Text strong>{state}</Typography.Text>
				<Typography.Text type="secondary">
					{formatString(texts.sessionsCount, String(status?.sessions.length ?? 0))}
				</Typography.Text>
			</div>
			<div className="ai-mode-actions">
				{!mcpEnabled
					? (
						<Button onClick={ai.openSettings}>{texts.openSettings}</Button>
					)
					: status?.active
						? (
							<Button danger onClick={ai.requestExit}>{texts.exit}</Button>
						)
						: (
							<Button
								type="primary"
								disabled={open > 0}
								title={open > 0 ? texts.enterBlocked : undefined}
								onClick={ai.requestEnter}
							>
								{texts.enter}
							</Button>
						)}
			</div>
			{open > 0 && !status?.active && (
				<Typography.Text type="secondary">{texts.enterBlocked}</Typography.Text>
			)}
		</Card>
	)
}

/** Карточка подключения: сессии клиентов или их конфигурации. */
function ConnectionCard() {
	const ai = useAiMode()
	const config = useConfig()
	const texts = LOCALES[config.lang].ai
	const status = ai.status
	const clients = ai.setup ? clientConfigs(ai.setup) : []

	if (status !== null && !status.mcpEnabled) {
		return (
			<Card size="small" title={texts.connectionTitle} className="ai-mode-card">
				<Alert type="warning" showIcon title={texts.mcpOffHint} />
				<Button className="ai-mode-settings" onClick={ai.openSettings}>
					{texts.openSettings}
				</Button>
			</Card>
		)
	}

	if ((status?.sessions.length ?? 0) > 0) {
		return (
			<Card size="small" title={texts.connectionTitle} className="ai-mode-card">
				<ul className="ai-mode-sessions">
					{(status?.sessions ?? []).map(session => (
						<li key={`${session.client}:${session.connectedAt}`}>
							<Typography.Text strong>{session.client}</Typography.Text>
							<Typography.Text>{session.version}</Typography.Text>
							<Typography.Text type="secondary">
								{texts.sessionConnected}: {formatTime(session.connectedAt)}
							</Typography.Text>
							<Typography.Text type="secondary">
								{texts.sessionLastCall}: {session.lastCallAt === null ? texts.noLastCall : formatTime(session.lastCallAt)}
							</Typography.Text>
						</li>
					))}
				</ul>
			</Card>
		)
	}

	const tabs = clients.map(client => ({
		key: client.id,
		label: client.name,
		children: (
			<div className="ai-mode-client">
				<pre className="ai-mode-json">{client.json}</pre>
				<Button size="small" onClick={() => ai.copyText(client.json)}>
					{texts.copy}
				</Button>
			</div>
		)
	}))

	return (
		<Card size="small" title={texts.connectionTitle} className="ai-mode-card">
			<Typography.Paragraph type="secondary">{texts.connectionEmpty}</Typography.Paragraph>
			<Typography.Paragraph type="secondary">{texts.connectionHint}</Typography.Paragraph>
			{ai.setupError !== null
				? <Alert type="error" showIcon title={ai.setupError} />
				: tabs.length > 0
					? <Tabs items={tabs} />
					: <Typography.Paragraph type="secondary">{texts.clientHint}</Typography.Paragraph>}
		</Card>
	)
}

/** Карточка предупреждений: бэкап, запущенная игра, несохранённые документы. */
function WarningsCard() {
	const ai = useAiMode()
	const archive = useArchiveGuard()
	const config = useConfig()
	const texts = LOCALES[config.lang].ai
	const status = ai.status
	const dirty = status?.dirty ?? []
	const open = status?.openDocuments ?? []
	const gameRunning = archive.status?.gameRunning ?? false

	return (
		<Card size="small" title={texts.warningsTitle} className="ai-mode-card">
			<div className="ai-mode-warning">
				<Typography.Text strong>{texts.backupTitle}</Typography.Text>
				<Typography.Text type="secondary">{status?.backup ?? texts.backupMissing}</Typography.Text>
			</div>
			{gameRunning && <Alert type="warning" showIcon title={texts.gameRunning} />}
			{/* В активном режиме документы реестра открыл агент: они закроются
			    при выходе, и предупреждение о входе к ним не относится. */}
			{!status?.active && open.length > dirty.length && (
				<Alert
					type="warning"
					showIcon
					title={texts.enterBlocked}
					description={open.map(document => document.name).join(', ')}
				/>
			)}
			{dirty.length > 0 && (
				<Alert
					type="warning"
					showIcon
					title={`${texts.dirtyTitle}: ${dirty.map(document => document.name).join(', ')}`}
					description={texts.dirtyHint}
				/>
			)}
		</Card>
	)
}

/** Карточка разрешений на записи архива. */
function GrantsCard() {
	const ai = useAiMode()
	const config = useConfig()
	const texts = LOCALES[config.lang].ai
	const grants = ai.status?.grants ?? []

	return (
		<Card size="small" title={texts.grantsTitle} className="ai-mode-card">
			{grants.length === 0
				? <Typography.Text type="secondary">{texts.grantsEmpty}</Typography.Text>
				: (
					<ul className="ai-mode-grants">
						{grants.map(grant => (
							<li key={`${grant.mode}:${grant.archiveName}`}>
								<Typography.Text strong>
									{grant.mode === 'write' ? texts.grantWrite : texts.grantRead}
								</Typography.Text>
								<Typography.Text>{grant.archiveName}</Typography.Text>
								<Typography.Text type="secondary">
									{texts.grantSince}: {formatTime(grant.since)}
								</Typography.Text>
								<Button size="small" onClick={() => ai.revoke(grant.mode, grant.archiveName)}>
									{texts.grantRevoke}
								</Button>
							</li>
						))}
					</ul>
				)}
		</Card>
	)
}

/** Карточка журнала последних вызовов MCP. */
function CallsCard() {
	const ai = useAiMode()
	const config = useConfig()
	const texts = LOCALES[config.lang].ai
	const calls = ai.status?.calls ?? []

	return (
		<Card size="small" title={texts.callsTitle} className="ai-mode-card">
			{calls.length === 0
				? <Typography.Text type="secondary">{texts.callsEmpty}</Typography.Text>
				: (
					<Table<AiCallDto>
						size="small"
						pagination={false}
						scroll={{ y: 260 }}
						rowKey={call => `${call.at}:${call.tool}:${call.target ?? ''}:${call.ms}`}
						dataSource={calls}
						columns={callColumns(texts)}
					/>
				)}
		</Card>
	)
}

/** Модалка «Режим AI»: одна колонка карточек. */
export function AiModeModal() {
	const ai = useAiMode()
	const config = useConfig()
	const texts = LOCALES[config.lang].ai

	return (
		<Modal
			open={ai.modalOpen}
			title={texts.title}
			width={760}
			centered
			onCancel={ai.closeModal}
			footer={(
				<Button onClick={ai.closeModal}>{LOCALES[config.lang].lists.close}</Button>
			)}
		>
			<div className="ai-mode">
				<StatusCard />
				<ConnectionCard />
				<WarningsCard />
				<GrantsCard />
				<CallsCard />
			</div>
		</Modal>
	)
}

/** Запрос доступа агента: ожидающий запрос из статуса. */
function PendingDialog() {
	const ai = useAiMode()
	const config = useConfig()
	const texts = LOCALES[config.lang].ai
	const pending = ai.status?.pending
	const [dontAsk, setDontAsk] = useState(false)

	if (!pending) {
		return null
	}

	const archiveKind = pending.kind === 'archive'
	const entries = (pending.entries ?? []).slice(0, 20)
	const modeText = pending.mode === 'write' ? texts.grantWrite : texts.grantRead

	function allow() {
		ai.allowPending(archiveKind && dontAsk)
	}

	return (
		<Modal
			open
			centered
			width={560}
			title={texts.requestTitle}
			closable={false}
			mask={{ closable: false }}
			footer={(
				<Space>
					<Button loading={ai.busy} onClick={ai.denyPending}>{texts.deny}</Button>
					<Button type="primary" loading={ai.busy} onClick={allow}>
						{archiveKind ? texts.allow : texts.enter}
					</Button>
				</Space>
			)}
		>
			<p>{formatString(archiveKind ? texts.requestArchive : texts.requestMode, pending.reason)}</p>
			{archiveKind && (
				<>
					<Typography.Text strong>{modeText}</Typography.Text>
					<ul className="ai-mode-pending-entries">
						{entries.map(entry => (
							<li key={entry}>
								<Typography.Text code>
									{entry === '*' ? texts.allEntries : entry}
								</Typography.Text>
							</li>
						))}
					</ul>
					<Checkbox
						className="ai-mode-dont-ask"
						checked={dontAsk}
						onChange={event => setDontAsk(event.target.checked)}
					>
						{texts.dontAsk}
					</Checkbox>
				</>
			)}
			<Typography.Text type="secondary">
				{formatString(texts.requestClient, pending.client)}
			</Typography.Text>
			<br />
			<Typography.Text type="secondary">
				{formatString(texts.requestTime, formatTime(pending.at))}
			</Typography.Text>
			{ai.error !== null && <Alert type="error" showIcon title={ai.error} />}
		</Modal>
	)
}

/** Диалоги режима AI: вход, выход с несохранёнными документами, запрос агента. */
export function AiModeDialogs() {
	const ai = useAiMode()
	const config = useConfig()
	const texts = LOCALES[config.lang].ai
	const archive = useArchiveGuard()
	const status = ai.status
	const pending = status?.pending ?? null

	return (
		<>
			<Modal
				open={ai.dialog === 'enter'}
				centered
				width={520}
				title={texts.enterTitle}
				okText={texts.enter}
				cancelText={texts.cancel}
				confirmLoading={ai.busy}
				onOk={ai.confirmEnter}
				onCancel={ai.closeDialog}
			>
				<p>{texts.enterText}</p>
				{(status?.openDocuments.length ?? 0) > 0 && (
					<Alert
						type="warning"
						showIcon
						title={texts.enterBlocked}
						description={status?.openDocuments.map(document => document.name).join(', ')}
					/>
				)}
				{archive.status?.gameRunning === true && (
					<Alert type="warning" showIcon title={texts.gameRunningEnter} />
				)}
				{ai.error !== null && <Alert type="error" showIcon title={ai.error} />}
			</Modal>

			<Modal
				open={ai.dialog === 'exit'}
				centered
				width={520}
				title={texts.exitDirtyTitle}
				closable={false}
				mask={{ closable: false }}
				footer={(
					<Space>
						<Button onClick={ai.closeDialog}>{texts.cancel}</Button>
						<Button danger loading={ai.busy} onClick={() => ai.confirmExit(false)}>
							{texts.exitDiscard}
						</Button>
						<Button type="primary" loading={ai.busy} onClick={() => ai.confirmExit(true)}>
							{texts.exitSave}
						</Button>
					</Space>
				)}
			>
				<p>{texts.exitDirtyText}</p>
				{(status?.dirty ?? []).map(document => (
					<Typography.Text key={document.docId} type="secondary">
						{document.name}
					</Typography.Text>
				))}
				{ai.error !== null && <Alert type="error" showIcon title={ai.error} />}
			</Modal>

			{pending !== null && <PendingDialog key={`${pending.kind}:${pending.at}`} />}
		</>
	)
}

/** Оверлей активного режима AI внутри `app-body`. */
export function AiModeOverlay() {
	const ai = useAiMode()
	const config = useConfig()
	const texts = LOCALES[config.lang].ai
	const operations = LOCALES[config.lang].operations
	const progress = useOperationProgress(['saveDocuments'])
	const status = ai.status

	if (status === null || !status.active) {
		return null
	}

	// Операцию показывает сам статус: событие прогресса приходит только во время
	// пересборки и не сообщает о завершении, поэтому надпись по нему залипала.
	const saving = status.operation === 'saveDocuments'
	const calls = status.calls.slice(0, 5)

	return (
		<div className="ai-mode-overlay" role="status">
			<div className="ai-mode-overlay-card">
				<LockOutlined className="ai-mode-overlay-icon" />
				<Typography.Title level={3}>{texts.overlayTitle}</Typography.Title>
				<Typography.Paragraph>{texts.overlayText}</Typography.Paragraph>
				{saving && (
					<Typography.Text type="secondary">
						{texts.overlaySaving} {progress.progress?.file ?? operations.save}
					</Typography.Text>
				)}
				<Typography.Text strong>{texts.overlayCalls}</Typography.Text>
				{calls.length === 0
					? <Typography.Text type="secondary">{texts.overlayEmpty}</Typography.Text>
					: (
						<ul className="ai-mode-overlay-calls">
							{calls.map(call => (
								<li key={`${call.at}:${call.tool}`}>
									<span>{formatTime(call.at)}</span>
									<span>{call.tool}</span>
									<span>{call.target ?? '—'}</span>
									<span>{call.ok ? texts.callOk : formatString(texts.callFailed, call.code ?? '')}</span>
								</li>
							))}
						</ul>
					)}
				<Button danger onClick={ai.requestExit}>{texts.overlayExit}</Button>
			</div>
		</div>
	)
}
