import {
	ExportOutlined,
	FileTextOutlined,
	ImportOutlined,
	MenuFoldOutlined,
	MenuUnfoldOutlined,
	SaveOutlined,
	UndoOutlined
} from '@ant-design/icons'
import type { DocumentClient, DocumentSession } from '@/api/documents'
import { documentClient } from '@/api/documents'
import { openPath } from '@/api/system'
import { loadGameTexts } from '@/api/texts'
import { useArchiveGuard } from '@/components/archive-guard'
import { EpfScopeDialog } from '@/components/epf-scope'
import { Header } from '@/components/header'
import { OperationProgressModal } from '@/components/operation-progress'
import { useConfig } from '@/config'
import { useEditorStore } from '@/stores/editor'
import { LOCALES } from '@/utilities/localization'
import { App, Button, Dropdown, Menu, Result, Spin, Tooltip } from 'antd'
import type { MenuProps } from 'antd'
import { useState } from 'react'
import { DefaultsProvider } from './components/defaults'
import { ExternalChangeDialog } from './components/external-change'
import { DocumentRefreshProvider } from './components/refresh'
import { ResetDialog } from './components/reset-dialog'
import { TrailerTable } from './components/trailer-table'
import { TruckTable } from './components/truck-table'
import { useDefaults } from './hooks/use-defaults'
import { useEditorSession } from './hooks/use-editor-session'
import { useEditorTexts } from './hooks/use-editor-texts'
import { useEpfTransfer } from './hooks/use-epf-transfer'
import { useExternalChanges } from './hooks/use-external-changes'
import { useSaveFlow } from './hooks/use-save-flow'
import { texts } from './texts'
import type { EditorPageProps } from './types'
import { fileName, menuLabel, toMessage } from './utilities'
import './editor.scss'

export type { EditorPageProps } from './types'

/** Страница редактора трака. */
export function EditorPage({
	name,
	kind = 'truck',
	modName = null,
	onBack,
	client = documentClient,
	texts: loadTexts = loadGameTexts,
	onSaved
}: EditorPageProps) {
	const { message, modal } = App.useApp()
	// Сессии — мутабельные объекты: zustand хранит только счётчик версии,
	// подписка сессии увеличивает его, и страница перерисовывается.
	useEditorStore(state => state.version)
	const config = useConfig()
	const { readOnly, reportChanged } = useArchiveGuard()
	const operations = LOCALES[config.lang].operations
	const epfTexts = LOCALES[config.lang].epf
	const externalTexts = LOCALES[config.lang].editor.externalChange
	const [menuOpen, setMenuOpen] = useState(false)

	const {
		data,
		error,
		sessions,
		hiddenAddons,
		watchKey,
		getData,
		setHiddenAddons,
		addHiddenImports,
		closeHiddenAddons,
		closeHiddenImports,
		closeAll,
		reloadPaths,
		openAddon,
		refreshDocument,
		refreshAll,
		refreshTruck
	} = useEditorSession({ name, kind, modName, client, message })

	const external = useExternalChanges({
		client,
		watchKey,
		getData,
		reloadPaths,
		message,
		docId: data?.session.docId ?? null
	})
	const { gameTexts, title } = useEditorTexts(loadTexts, data, name)

	const saveFlow = useSaveFlow({
		client,
		data,
		sessions,
		readOnly,
		reportChanged,
		message,
		modal,
		operations,
		texts,
		externalDirty: external.externalDirty,
		resetExternal: external.resetExternal,
		markExternalSaved: external.markExternalSaved,
		closeHiddenAddons,
		closeHiddenImports,
		closeAll,
		onBack,
		onSaved
	})

	const epf = useEpfTransfer({
		name,
		data,
		sessions,
		client,
		readOnly,
		reportChanged,
		message,
		epfTexts,
		setBusy: saveFlow.setBusy,
		refreshAll,
		addHiddenImports
	})

	const defaults = useDefaults({
		kind,
		data,
		hiddenAddons,
		setHiddenAddons,
		client,
		message,
		texts,
		refreshAll,
		resetExternal: external.resetExternal,
		rememberUnmark: saveFlow.rememberUnmark
	})

	function openFile(session: DocumentSession) {
		void openPath(session.path).catch((reason: unknown) => message.error(toMessage(reason)))
	}

	const fileGroups = data
		? [
			{ key: 'main', label: texts.main, sessions: [data.session] },
			{
				key: 'engines',
				label: texts.engines,
				sessions: data.related.filter(item => item.kind === 'engines').map(item => item.session)
			},
			{
				key: 'gearboxes',
				label: texts.gearboxes,
				sessions: data.related.filter(item => item.kind === 'gearboxes').map(item => item.session)
			},
			{
				key: 'suspensions',
				label: texts.suspensions,
				sessions: data.related.filter(item => item.kind === 'suspensions').map(item => item.session)
			},
			{
				key: 'wheels',
				label: texts.wheels,
				sessions: data.related.filter(item => item.kind === 'wheels').map(item => item.session)
			},
			{
				key: 'winches',
				label: texts.winches,
				sessions: data.related.filter(item => item.kind === 'winches').map(item => item.session)
			}
		].filter(group => group.sessions.length > 0)
		: []

	const items: MenuProps['items'] = [
		{
			key: 'reset',
			label: menuLabel(texts.reset, <UndoOutlined />),
			disabled: !data,
			onClick: defaults.openReset
		},
		{
			key: 'export',
			label: menuLabel(texts.exportEpf, <ExportOutlined />),
			disabled: !data,
			onClick: () => epf.openEpf('export')
		},
		{
			key: 'import',
			label: menuLabel(texts.importEpf, <ImportOutlined />),
			disabled: !data,
			onClick: () => epf.openEpf('import')
		}
	]

	if (config.advancedMode && fileGroups.length > 0) {
		items.push({ type: 'divider' })
		items.push({
			key: 'files',
			label: texts.files,
			children: fileGroups.map(group => ({
				key: `files-${group.key}`,
				label: group.label,
				children: group.sessions.map(session => ({
					key: `file-${session.path}`,
					label: menuLabel(fileName(session.path), <FileTextOutlined />),
					onClick: () => openFile(session)
				}))
			}))
		})
	}

	return (
		<div className="editor-page">
			<Header
				text={title}
				withBack
				onBack={saveFlow.back}
				extra={(
					<>
						<Dropdown
							menu={{ items }}
							placement="bottomRight"
							trigger={['click']}
							open={menuOpen}
							onOpenChange={setMenuOpen}
						>
							<Button
								aria-label="editor-menu"
								className="editor-page-button"
								type="text"
								shape="circle"
								icon={menuOpen ? <MenuUnfoldOutlined /> : <MenuFoldOutlined />}
							/>
						</Dropdown>
						<div className="editor-save">
							<Tooltip title={texts.save}>
								<Button
									aria-label="save"
									className="editor-page-button"
									type="text"
									shape="circle"
									loading={saveFlow.busy}
									disabled={!data || !saveFlow.dirty}
									icon={<SaveOutlined />}
									onClick={() => void saveFlow.save()}
								/>
							</Tooltip>
							{saveFlow.dirty && (
								<span
									className="editor-page-dirty"
									aria-label="unsaved"
									title={texts.unsaved}
								>
									*
								</span>
							)}
						</div>
					</>
				)}
			/>

			<div className="editor-page-content">
				<DocumentRefreshProvider value={refreshDocument}>
					<DefaultsProvider values={defaults.defaults}>
						{error
						? (
							<Result
								status="error"
								title={texts.loadError}
								subTitle={error}
								extra={<Button onClick={saveFlow.back}>{texts.close}</Button>}
							/>
						)
						: data
							? kind === 'trailer'
								? (
									<TrailerTable
										session={data.session}
										truck={data.truck}
									/>
								)
								: (
									<TruckTable
										session={data.session}
										truck={data.truck}
										related={data.related}
										addons={data.addons}
										gameTexts={gameTexts}
										onOpenAddon={openAddon}
										onRefresh={refreshTruck}
									/>
								)
								: (
									<div className="editor-page-loading">
										<Spin size="large" />
									</div>
								)}
					</DefaultsProvider>
				</DocumentRefreshProvider>
			</div>

			{saveFlow.saving && (
				<OperationProgressModal
					open
					title={operations.save}
					progress={saveFlow.saveProgress.progress}
					cancellable={false}
					cancelText={operations.cancel}
					onCancel={() => {}}
					text={saveFlow.progressText}
				/>
			)}
			<ResetDialog
				open={defaults.resetOpen}
				scope={defaults.resetScope}
				hasRelated={Boolean(data && data.related.length > 0)}
				hasActions={kind !== 'trailer'}
				busy={defaults.resetBusy}
				texts={texts}
				onChange={defaults.setResetScope}
				onConfirm={() => void defaults.confirmReset()}
				onCancel={() => defaults.setResetOpen(false)}
			/>
			<EpfScopeDialog
				open={epf.epfAction !== null}
				title={epf.epfAction === 'import' ? epfTexts.importTitle : epfTexts.exportTitle}
				texts={epfTexts}
				scope={epf.epfScope}
				onScopeChange={epf.setEpfScope}
				okText={epf.epfAction === 'import' ? epfTexts.importAction : epfTexts.exportAction}
				cancelText={epfTexts.cancel}
				onOk={epf.confirmEpf}
				onCancel={() => epf.setEpfAction(null)}
			/>
			{external.external && (
				<ExternalChangeDialog
					open
					files={external.external.files}
					texts={externalTexts}
					onReload={external.reloadExternal}
					onKeep={external.keepExternal}
				/>
			)}
		</div>
	)
}
