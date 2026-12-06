import type { GameTexts } from '@/api/bindings'
import type { Locale } from '@/utilities/localization'
import { formatString } from '@/utilities/strings'
import { Checkbox, Select, Tag } from 'antd'
import { memo } from 'react'
import { vehicleImage } from '../images'
import type { TransferCategory, TransferRow } from '../epf-transfer'
import { vehicleName } from '../utilities'
import { Highlight } from './highlight'

/** Режим списка: импорт показывает источники, экспорт — только файлы. */
export type TransferListMode = 'import' | 'export'

/** Режим списка: импорт показывает источники, экспорт — только файлы. */
export interface TransferListProps {
	/** Строки после фильтров и сортировки. */
	rows: TransferRow[]

	/** Режим списка. */
	mode: TransferListMode

	/** Категория списка. */
	category: TransferCategory

	/** Выбранные строки. */
	selected: ReadonlySet<string>

	/** Индекс выбранного источника по ключу строки. */
	sources: Readonly<Record<string, number>>

	/** Строка поиска: совпадения в названии подсвечиваются. */
	search: string

	/** Игровые переводы названий. */
	gameTexts: GameTexts | null

	/** Тексты списка. */
	texts: Locale['lists']

	/** Тексты `.epf`. */
	epf: Locale['epf']

	/** Подпись класса трака; `null` — неизвестен. */
	typeLabel(value: string | null): string | null

	/** Переключает строку. */
	onToggle(key: string): void

	/** Меняет источник значений строки. */
	onSourceChange(key: string, index: number): void
}

/** Параметры шапки выбора. */
export interface TransferSelectHeaderProps {
	/** Все видимые доступные строки выбраны. */
	allSelected: boolean

	/** Часть видимых доступных строк выбрана. */
	indeterminate: boolean

	/** Сколько строк выбрано всего. */
	selected: number

	/** Нет доступных строк: выбирать нечего. */
	disabled: boolean

	/** Тексты `.epf`. */
	epf: Locale['epf']

	/** Переключает выбор всех видимых доступных строк. */
	onToggleAll(): void
}

/**
 * Шапка выбора: «Выбрать все»/«Снять выбор» и счётчик выбранного.
 *
 * Подпись меняется на «Снять выбор», когда выбраны все видимые доступные
 * строки: повторное нажатие снимает выбор.
 */
export function TransferSelectHeader({
	allSelected,
	indeterminate,
	selected,
	disabled,
	epf,
	onToggleAll
}: TransferSelectHeaderProps) {
	return (
		<div className="epf-transfer-select">
			<Checkbox
				checked={allSelected}
				indeterminate={!allSelected && indeterminate}
				disabled={disabled}
				onChange={onToggleAll}
			>
				{allSelected ? epf.clearAll : epf.selectAll}
			</Checkbox>
			<span className="epf-transfer-selected">
				{formatString(epf.selected, String(selected))}
			</span>
		</div>
	)
}

/** Параметры одной строки списка. */
interface TransferRowViewProps {
	/** Строка списка. */
	row: TransferRow

	/** Режим списка. */
	mode: TransferListMode

	/** Категория списка: от неё зависит картинка. */
	category: TransferCategory

	/** Строка выбрана. */
	checked: boolean

	/** Индекс выбранного источника. */
	sourceIndex: number

	/** Строка поиска: совпадения в названии подсвечиваются. */
	search: string

	/** Игровые переводы названий. */
	gameTexts: GameTexts | null

	/** Тексты списка. */
	texts: Locale['lists']

	/** Тексты `.epf`. */
	epf: Locale['epf']

	/** Подпись класса трака; `null` — неизвестен. */
	typeLabel(value: string | null): string | null

	/** Переключает строку. */
	onToggle(key: string): void

	/** Меняет источник значений строки. */
	onSourceChange(key: string, index: number): void
}

/**
 * Строка списка.
 *
 * Мемоизирована: при выборе одной строки остальные не перерисовываются.
 * Все колбэки и тексты приходят из модалки стабильными (`useCallback`,
 * константы локали), поэтому сравнение пропсов даёт равенство.
 */
const TransferRowView = memo(function TransferRowView({
	mode,
	category,
	row,
	checked,
	sourceIndex,
	search,
	gameTexts,
	texts,
	epf,
	typeLabel,
	onToggle,
	onSourceChange
}: TransferRowViewProps) {
	const source = row.sources[sourceIndex] ?? row.sources[0]
	const type = typeLabel(row.file.truckType)
	const reason = row.reason === 'empty' ? epf.noData : epf.missing

	return (
		<div
			className={[
				'epf-transfer-row',
				checked ? 'is-checked' : '',
				row.available ? '' : 'is-disabled'
			].filter(Boolean).join(' ')}
			role="checkbox"
			aria-checked={checked}
			aria-disabled={!row.available}
			data-transfer-key={row.key}
			tabIndex={row.available ? 0 : -1}
			onClick={() => {
				if (row.available) {
					onToggle(row.key)
				}
			}}
			onKeyDown={event => {
				if (!row.available) {
					return
				}

				if (event.key === 'Enter' || event.key === ' ') {
					event.preventDefault()
					onToggle(row.key)
				}
			}}
		>
			<span
				className="epf-transfer-check"
				onClick={event => event.stopPropagation()}
			>
				<Checkbox
					checked={checked}
					disabled={!row.available}
					onChange={() => {
						if (row.available) {
							onToggle(row.key)
						}
					}}
				/>
			</span>
			<img
				className="epf-transfer-image"
				src={vehicleImage(category, row.file.name)}
				alt=""
				loading="lazy"
				draggable={false}
			/>
			<div className="epf-transfer-row-body">
				<div className="epf-transfer-title">
					<Highlight text={vehicleName(row.file, gameTexts)} search={search} />
				</div>
				<div className="epf-transfer-tags">
					<Tag>
						{row.file.dlc ?? row.file.modName ?? texts.mainSource}
					</Tag>
					{type && <Tag>{type}</Tag>}
					{row.file.modName && <span className="lists-mark-mod">{texts.modMark}</span>}
					{row.available
						? null
						: (
							<Tag color="error" className="epf-transfer-reason">
								{reason}
							</Tag>
						)}
				</div>
				{mode === 'import' && source && (
					<div
						className="epf-transfer-source"
						onClick={event => event.stopPropagation()}
					>
						<span className="epf-transfer-source-label">
							{epf.source}
						</span>
						{row.sources.length > 1
							? (
								<Select
									className="epf-transfer-source-select"
									size="small"
									value={sourceIndex}
									popupMatchSelectWidth={false}
									options={row.sources.map((item, index) => ({
										value: index,
										label: item.label
									}))}
									onChange={value => onSourceChange(row.key, value)}
								/>
							)
							: (
								<span className="epf-transfer-source-name">
									{source.label}
								</span>
							)}
						<span className="epf-transfer-source-info">
							{sourceCounts(source.entry, epf)}
						</span>
						{source.entry.exportedAt && (
							<span className="epf-transfer-source-date">
								{formatString(epf.exportedAt, formatDate(source.entry.exportedAt))}
							</span>
						)}
					</div>
				)}
			</div>
		</div>
	)
})

/**
 * Список автомобилей модалки импорта и экспорта.
 *
 * Строка кликабельна и переключает галочку; клик по выбору источника
 * выбор строки не переключает. Недоступные строки («Нет в архиве»,
 * «Нет данных») выключены и подсказывают причину.
 */
export function TransferList({
	rows,
	mode,
	category,
	selected,
	sources,
	search,
	gameTexts,
	texts,
	epf,
	typeLabel,
	onToggle,
	onSourceChange
}: TransferListProps) {
	if (rows.length === 0) {
		return (
			<div className="epf-transfer-empty">
				{texts.nothingFound}
			</div>
		)
	}

	return (
		<div className="epf-transfer-rows">
			{rows.map(row => (
				<TransferRowView
					key={row.key}
					row={row}
					mode={mode}
					category={category}
					checked={selected.has(row.key)}
					sourceIndex={sources[row.key] ?? row.sourceIndex}
					search={search}
					gameTexts={gameTexts}
					texts={texts}
					epf={epf}
					typeLabel={typeLabel}
					onToggle={onToggle}
					onSourceChange={onSourceChange}
				/>
			))}
		</div>
	)
}

/** Счётчики источника: атрибуты, связанные документы и аддоны. */
function sourceCounts(entry: TransferRow['sources'][number]['entry'], epf: Locale['epf']): string {
	return [
		`${entry.attributes} ${epf.attributes}`,
		`${entry.related} ${epf.relatedCount}`,
		`${entry.addons} ${epf.addonsCount}`
	].join(', ')
}

/** Дата экспорта источника в местном времени; невалидная строка показывается как есть. */
function formatDate(value: string): string {
	const date = new Date(value)

	if (Number.isNaN(date.getTime())) {
		return value
	}

	return date.toLocaleString(undefined, {
		day: '2-digit',
		month: '2-digit',
		year: 'numeric',
		hour: '2-digit',
		minute: '2-digit'
	})
}
