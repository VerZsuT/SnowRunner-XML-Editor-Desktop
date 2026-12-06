import type { LegacyCandidateDto } from '@/api/bindings'
import { legacyScan } from '@/api/legacy'
import { gameDataReady, saveConfig } from '@/api/settings'
import { AiModeDialogs, AiModeModal, AiModeOverlay, AiModeProvider } from '@/components/ai-mode'
import { ArchiveGuardProvider, ArchiveLockedBanner } from '@/components/archive-guard'
import { LegacyImportModal } from '@/components/legacy-import'
import { MenuBar } from '@/components/menu-bar'
import { RecoveryProvider } from '@/components/recovery'
import { SettingsModal } from '@/components/settings'
import { UpdateAlert } from '@/components/update-alert'
import { WhatsNew } from '@/components/whats-new'
import { applyConfig, useConfig } from '@/config'
import { EditorPage } from '@/pages/editor'
import { ListsPage } from '@/pages/lists'
import { WelcomePage } from '@/pages/welcome'
import { useEffect, useRef, useState } from 'react'

/** Открытый документ автомобиля. */
interface Selection {
	/** Имя файла без расширения. */
	name: string

	/** Вид документа. */
	kind: 'truck' | 'trailer'

	/** Мод, из которого открыт файл. */
	modName: string | null
}

/**
 * Корневой экран: списки, редактор и первоначальная настройка.
 *
 * Навигация плоская: экран задаётся открытым документом или проверкой игровых данных.
 * Уведомление об обновлении и окно «Что нового» живут над экраном.
 */
export function App() {
	const config = useConfig()
	const [selected, setSelected] = useState<Selection | null>(null)
	const [settings, setSettings] = useState(false)
	const [gameReady, setGameReady] = useState<boolean | null>(null)
	const [whatsNew, setWhatsNew] = useState(false)
	const [legacyCandidates, setLegacyCandidates] = useState<LegacyCandidateDto[]>([])
	const [legacyOpen, setLegacyOpen] = useState(false)
	const [filesRevision, setFilesRevision] = useState(0)
	const legacyScanned = useRef(false)

	useEffect(() => {
		let cancelled = false

		gameDataReady().then(
			ready => {
				if (!cancelled) {
					setGameReady(ready)
				}
			},
			() => {
				// Ошибка проверки не должна запирать программу в первоначальной настройке.
				if (!cancelled) {
					setGameReady(true)
				}
			}
		)

		return () => {
			cancelled = true
		}
	}, [])

	useEffect(() => {
		// Данные 1.4.0 ищутся один раз при пустой настройке: после импорта путь
		// к игре уже записан, и повторный скан показал бы окно зря.
		if (gameReady !== false || config.initialPath || legacyScanned.current) {
			return
		}

		legacyScanned.current = true

		void legacyScan().then(
			candidates => {
				if (candidates.length > 0) {
					setLegacyCandidates(candidates)
					setLegacyOpen(true)
				}
			},
			() => {
				// Ошибка сканирования не мешает обычной первоначальной настройке.
			}
		)
	}, [config.initialPath, gameReady])

	useEffect(() => {
		// Первоначальная настройка не перекрывается окном «Что нового».
		if (!config.openWhatsNew || !gameReady) {
			return
		}

		const timer = setTimeout(() => setWhatsNew(true), 1000)

		return () => clearTimeout(timer)
	}, [config.openWhatsNew, gameReady])

	async function closeWhatsNew(open: boolean) {
		setWhatsNew(open)

		if (open) {
			return
		}

		// Сохраняется текущий снимок настроек: повторное чтение файла
		// перезаписало бы правки, сделанные в окне настроек.
		const current = applyConfig({ openWhatsNew: false })

		try {
			await saveConfig({ ...current, openWhatsNew: false })
		} catch {
			// Несохранённый флаг покажет окно ещё раз при следующем запуске.
		}
	}

	const listsReady = gameReady === true
	const listsHidden = selected !== null

	let page

	if (selected) {
		page = (
			<EditorPage
				name={selected.name}
				kind={selected.kind}
				modName={selected.modName}
				onBack={() => setSelected(null)}
				onSaved={() => setFilesRevision(value => value + 1)}
			/>
		)
	} else if (gameReady === false) {
		page = <WelcomePage />
	}

	return (
		<ArchiveGuardProvider ready={gameReady === true}>
			{/* Автопоказ восстановления ждёт закрытия «Что нового»: иначе окна
			    перекрыли бы друг друга, а решения принимались бы вслепую. */}
			<RecoveryProvider ready={gameReady === true && !whatsNew && !config.openWhatsNew}>
				<AiModeProvider
					onOpenSettings={() => setSettings(true)}
					onFilesChanged={() => setFilesRevision(value => value + 1)}
				>
					<div className="app">
						<MenuBar
							onSettings={() => setSettings(true)}
							onWhatsNew={() => setWhatsNew(true)}
						/>
						<ArchiveLockedBanner />
						<div className="app-body">
							{/* Список остаётся смонтированным: при возврате из редактора сохраняются
							    фильтры, вид и позиция скролла, а файлы не запрашиваются заново. */}
							{listsReady && (
								<div className={listsHidden ? 'app-screen app-screen-hidden' : 'app-screen'}>
									<ListsPage
										active={!listsHidden}
										filesRevision={filesRevision}
										onOpen={(name, kind, modName) => setSelected({ name, kind, modName })}
									/>
								</div>
							)}
							{page}
							<AiModeOverlay />
						</div>
						<AiModeModal />
						<AiModeDialogs />
						{/* Окно импорта показывается до шагов настройки: перенесённый язык
						    иначе перетёр бы выбор на шаге 0. «Позже» его просто скрывает. */}
						<LegacyImportModal
							open={legacyOpen}
							candidates={legacyCandidates}
							onClose={() => setLegacyOpen(false)}
						/>
						<SettingsModal open={settings} onClose={() => setSettings(false)} />
						<UpdateAlert />
						<WhatsNew open={whatsNew} onOpenChange={open => void closeWhatsNew(open)} />
					</div>
				</AiModeProvider>
			</RecoveryProvider>
		</ArchiveGuardProvider>
	)
}
