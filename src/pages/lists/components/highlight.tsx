import { Fragment } from 'react'
import { searchSegments } from '../utilities'

/** Параметры подсветки поиска. */
export interface HighlightProps {
	/** Название, в котором подсвечиваются совпадения. */
	text: string

	/** Строка поиска. */
	search: string
}

/**
 * Название с подсветкой совпадений поиска.
 *
 * Подсветка общая для основного списка и модалки импорта/экспорта, поэтому
 * компонент вынесен из карточки в отдельный файл.
 */
export function Highlight({ text, search }: HighlightProps) {
	const segments = searchSegments(text, search)

	return (
		<>
			{segments.map((segment, index) => (
				segment.match
					? <span key={index} className="lists-match">{segment.text}</span>
					: <Fragment key={index}>{segment.text}</Fragment>
			))}
		</>
	)
}
