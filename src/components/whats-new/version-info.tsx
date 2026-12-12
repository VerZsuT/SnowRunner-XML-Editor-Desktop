import './version-info.scss'

/** Один пункт списка изменений версии. */
export interface VersionChange {
	/** Короткое название изменения. */
	title: string

	/** Описание изменения. */
	text: string
}

/** Параметры информации о версии. */
export interface VersionInfoProps {
	/** Изменения в данной версии. */
	changes: VersionChange[]
}

/** Список изменений версии. */
export function VersionInfo({ changes }: VersionInfoProps) {
	return (
		<ul className="version-info">
			{changes.map(item => (
				<li key={item.title}>
					<strong>{item.title}</strong>
					<span>{item.text}</span>
				</li>
			))}
		</ul>
	)
}
