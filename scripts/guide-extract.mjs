// Одноразовое извлечение official `guide.pdf` в `src-tauri/assets/guide.json.gz`
// (план 14, §4.16). PDF в git не хранится: после сборки ассета файл удаляется.
//
// Зависимость `pdfjs-dist` ставится во временный каталог, чтобы не менять
// package.json проекта:
//
//   $dir = Join-Path $env:TEMP 'sxmle-guide'
//   npm i --no-save pdfjs-dist --prefix $dir
//   node scripts/guide-extract.mjs
//
// Или явно: `PDFJS_DIR=<...>/node_modules/pdfjs-dist node scripts/guide-extract.mjs`.
// Скрипт идемпотентен: читает `guide.pdf` из корня репозитория и перезаписывает ассет.

import { readFile, writeFile, mkdir } from 'node:fs/promises'
import { existsSync } from 'node:fs'
import { gzipSync } from 'node:zlib'
import { tmpdir } from 'node:os'
import path from 'node:path'
import { pathToFileURL } from 'node:url'

const ROOT = path.resolve(import.meta.dirname, '..')
const PDF_PATH = path.join(ROOT, 'guide.pdf')
const OUT_PATH = path.join(ROOT, 'src-tauri', 'assets', 'guide.json.gz')
const PDFJS_DIR = process.env.PDFJS_DIR
	?? path.join(tmpdir(), 'sxmle-guide', 'node_modules', 'pdfjs-dist')

/** Предел части текста: ответ инструмента ≤ 16 КиБ, запас на JSON-обёртку и экранирование. */
const PART_LIMIT = 16 * 1024 - 2048
/** Зарезервированные id глав программы (`guide_app.rs`). */
const RESERVED_IDS = new Set(['start', 'api-addons', 'api-wheels', 'api-fields', 'api-permissions', 'api-errors'])
/** Минимальная длина собственного текста раздела; короче — берём всё поддерево. */
const OWN_TEXT_MIN = 24

if (!existsSync(PDF_PATH)) {
	console.error(`guide.pdf not found: ${PDF_PATH}`)
	process.exit(1)
}

const pdfjs = await import(pathToFileURL(path.join(PDFJS_DIR, 'legacy', 'build', 'pdf.mjs')).href)
const { getDocument, Util } = pdfjs.default ?? pdfjs

/** Кириллические гомоглифы → латиница для стабильных слаг-ids. */
const HOMOGLYPHS = {
	а: 'a', в: 'b', е: 'e', ё: 'e', к: 'k', м: 'm', н: 'h', о: 'o', р: 'p', с: 'c',
	т: 't', у: 'y', х: 'x', і: 'i', ј: 'j', ѕ: 's', ԁ: 'd', ԛ: 'q', ԝ: 'w', һ: 'h',
}
const TRANSLIT = {
	б: 'b', г: 'g', д: 'd', ж: 'zh', з: 'z', и: 'i', й: 'y', л: 'l', п: 'p', ф: 'f',
	ц: 'ts', ч: 'ch', ш: 'sh', щ: 'sch', ъ: '', ы: 'y', ь: '', э: 'e', ю: 'yu', я: 'ya',
}

const doc = await getDocument({ data: new Uint8Array(await readFile(PDF_PATH)), useSystemFonts: true }).promise
const outline = (await doc.getOutline()) ?? []
const viewports = new Map()

console.log(`PDF: ${doc.numPages} pages, outline roots: ${outline.length}`)
if (outline.length === 0) {
	console.error('PDF has no outline; heading-based splitting is not implemented.')
	process.exit(1)
}

/** Позиция раздела: страница (1-based) и верх строки в координатах вьюпорта. */
async function resolvePosition(dest) {
	let destination = dest
	if (typeof destination === 'string') destination = await doc.getDestination(destination)
	if (!Array.isArray(destination)) return null
	const ref = destination[0]
	if (ref === null || typeof ref !== 'object') return null
	const page = (await doc.getPageIndex(ref)) + 1
	let viewport = viewports.get(page)
	if (!viewport) {
		const pageObject = await doc.getPage(page)
		viewport = pageObject.getViewport({ scale: 1 })
		viewports.set(page, viewport)
	}
	const top = typeof destination[3] === 'number' ? viewport.height - destination[3] : null
	return { page, top }
}

const usedIds = new Set()
function uniqueId(slug) {
	const base = RESERVED_IDS.has(slug) ? `${slug}-guide` : slug
	if (!usedIds.has(base)) {
		usedIds.add(base)
		return base
	}
	let suffix = 2
	while (usedIds.has(`${base}-${suffix}`)) suffix += 1
	const id = `${base}-${suffix}`
	usedIds.add(id)
	return id
}

/** Плоское оглавление в порядке документа. */
async function flatten(items, level, parent, out) {
	for (const item of items) {
		const title = cleanTitle(item.title)
		const id = uniqueId(slugify(title))
		const position = await resolvePosition(item.dest)
		out.push({
			id,
			title,
			level,
			parent,
			startPage: position?.page ?? null,
			startTop: position?.top ?? null,
		})
		if (item.items?.length) await flatten(item.items, level + 1, id, out)
	}
}

const chapters = []
await flatten(outline, 0, null, chapters)
console.log(`Outlined sections: ${chapters.length}`)

// Строки всех страниц: `{ pages: [{ lines, medianGap, height }] }`.
const pages = []
for (let number = 1; number <= doc.numPages; number += 1) {
	const page = await doc.getPage(number)
	const viewport = page.getViewport({ scale: 1 })
	viewports.set(number, viewport)
	const content = await page.getTextContent()
	const rows = new Map()
	for (const entry of content.items) {
		if (!entry.str) continue
		const transform = Util.transform(viewport.transform, entry.transform)
		const key = Math.round(transform[5])
		if (!rows.has(key)) rows.set(key, [])
		rows.get(key).push({ x: transform[4], text: entry.str })
	}
	const lines = [...rows.entries()]
		.sort((a, b) => a[0] - b[0])
		.map(([y, cells]) => {
			cells.sort((a, b) => a.x - b.x)
			return { y, x: cells[0].x, text: cells.map((cell) => cell.text).join(' ').replace(/\s+/g, ' ').trim() }
		})
		.filter((line) => line.text.length > 0)
	const gaps = []
	for (let i = 1; i < lines.length; i += 1) gaps.push(lines[i].y - lines[i - 1].y)
	gaps.sort((a, b) => a - b)
	const medianGap = gaps.length > 0 ? gaps[Math.floor(gaps.length / 2)] : 14
	pages.push({ lines, medianGap, height: viewport.height })
}

/** Убирает колонтитулы и номера страниц: полосы сверху/снизу и частые тексты. */
function dropFurniture() {
	const counters = new Map()
	for (const page of pages) {
		for (const line of page.lines) {
			const inFurnitureZone = line.y < page.height * 0.06 || line.y > page.height * 0.9
			if (!inFurnitureZone) continue
			const key = normalizeKey(line.text)
			if (!key) continue
			counters.set(key, (counters.get(key) ?? 0) + 1)
		}
	}
	const furniture = new Set()
	for (const [key, count] of counters) {
		if (count > Math.max(3, pages.length * 0.03)) furniture.add(key)
	}
	for (const page of pages) {
		page.lines = page.lines.filter((line) => {
			const inFurnitureZone = line.y < page.height * 0.06 || line.y > page.height * 0.9
			if (!inFurnitureZone) return true
			const key = normalizeKey(line.text)
			return !furniture.has(key) && !/^\d{1,4}$/.test(key)
		})
	}
}
dropFurniture()

function normalizeKey(text) {
	const mapped = text
		.split('')
		.map((char) => HOMOGLYPHS[char.toLowerCase()] ?? char)
		.join('')
	return mapped.toLowerCase().replace(/[^a-z0-9а-яё]+/gi, '')
}

function cleanTitle(title) {
	return title
		.split('')
		.map((char) => HOMOGLYPHS[char.toLowerCase()] ?? char)
		.join('')
		.replace(/\s+/g, ' ')
		.trim()
}

function slugify(title) {
	const numbering = title.match(/^\d+(?:\.\d+)*\.?\s*/)?.[0] ?? ''
	const prefix = numbering.replace(/\D+/g, '-').replace(/^-+|-+$/g, '')
	const stripped = title.slice(numbering.length)
	const latin = stripped
		.split('')
		.map((char) => {
			const lower = char.toLowerCase()
			const mapped = HOMOGLYPHS[lower] ?? TRANSLIT[lower]
			if (mapped !== undefined) return mapped
			return lower === char.toUpperCase() ? char : lower
		})
		.join('')
	const slug = latin.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '')
	if (prefix && slug) return `${prefix}-${slug}`
	return prefix || slug || 'section'
}

/** Индекс первого раздела после поддерева `index`. */
function subtreeEnd(index) {
	const level = chapters[index].level
	for (let i = index + 1; i < chapters.length; i += 1) {
		if (chapters[i].level <= level) return i
	}
	return chapters.length
}

function positionOf(chapter) {
	return chapter.startPage === null ? null : { page: chapter.startPage, top: chapter.startTop }
}

/** Строки диапазона: от заголовка `start` до заголовка `end` (не включая). */
function collectLines(start, end) {
	const result = []
	if (start.page === null) return result
	const lastPage = end?.page ?? pages.length
	for (let page = start.page; page <= lastPage; page += 1) {
		for (const line of pages[page - 1].lines) {
			if (page === start.page && start.top !== null && line.y < start.top + 1) continue
			if (end && page === end.page && end.top !== null && line.y >= end.top - 1) continue
			result.push({ ...line, page, medianGap: pages[page - 1].medianGap })
		}
	}
	return result
}

/** Убирает строки самого заголовка в начале текста раздела. */
function stripHeadingLines(lines, title) {
	const target = normalizeKey(title)
	if (!target) return lines
	let accumulated = ''
	for (let i = 0; i < Math.min(lines.length, 5); i += 1) {
		const key = normalizeKey(lines[i].text)
		if (!key) break
		if (i === 0 && !target.startsWith(key)) return lines
		accumulated += key
		if (accumulated === target) {
			lines.splice(0, i + 1)
			return lines
		}
		if (!target.startsWith(accumulated)) break
	}
	if (lines.length > 0 && normalizeKey(lines[0].text) === target) lines.shift()
	return lines
}

/** Склеивает строки: переносы слов сворачиваются, XML/списки/абзацы — с новой строки. */
function joinLines(lines) {
	const out = []
	let previous = null
	for (const line of lines) {
		if (!previous) {
			out.push(line.text)
			previous = line
			continue
		}
		const gap = line.page === previous.page ? line.y - previous.y : 0
		const medianGap = line.medianGap ?? 14
		let separator = ' '
		if (line.text.startsWith('<')) {
			separator = '\n'
		} else if (/^[•·◦○●▪*]\s/.test(line.text) || /^o\s+[A-Z]/.test(line.text)) {
			separator = '\n'
		} else if (gap > Math.max(22, medianGap * 1.7)) {
			separator = '\n\n'
		} else if (/[a-z]-$/.test(previous.text) && /^[a-z]/.test(line.text)) {
			// Перенос слова по дефису: дефис и пробел убираем.
			out[out.length - 1] = out[out.length - 1].slice(0, -1)
			separator = ''
		}
		out.push(separator + line.text)
		previous = line
	}
	return out.join('')
}

function normalizeText(text) {
	return text
		.replace(/\r/g, '')
		.replace(/[ \t]+\n/g, '\n')
		.replace(/\n[ \t]+/g, '\n')
		.replace(/ {2,}/g, ' ')
		.replace(/\n{3,}/g, '\n\n')
		.trim()
}

function textOfRange(start, end, title) {
	let lines = collectLines(start, end)
	lines = stripHeadingLines(lines, title)
	return normalizeText(joinLines(lines))
}

/** Нарезка текста на части ≤ PART_LIMIT байт; сумма частей равна тексту. */
function splitParts(text) {
	if (Buffer.byteLength(text) <= PART_LIMIT) return [text]
	const parts = []
	let start = 0
	while (true) {
		if (Buffer.byteLength(text.slice(start)) <= PART_LIMIT) {
			parts.push(text.slice(start))
			break
		}
		let end = start
		let bytes = 0
		while (end < text.length) {
			const codePoint = text.codePointAt(end)
			const size = codePoint > 0xffff ? 2 : 1
			const length = Buffer.byteLength(text.slice(end, end + size))
			if (bytes + length > PART_LIMIT) break
			bytes += length
			end += size
		}
		const floor = start + Math.floor(PART_LIMIT / 2)
		const window = text.slice(floor, end)
		let cut = -1
		const paragraph = window.lastIndexOf('\n\n')
		if (paragraph >= 0) cut = floor + paragraph + 2
		if (cut < 0) {
			const newline = window.lastIndexOf('\n')
			if (newline >= 0) cut = floor + newline + 1
		}
		if (cut < 0) {
			const space = window.lastIndexOf(' ')
			if (space >= 0) cut = floor + space + 1
		}
		if (cut <= start) cut = end
		parts.push(text.slice(start, cut))
		start = cut
	}
	return parts
}

// Тексты разделов и сборка ассета.
let emptyAfterFallback = 0
let ownTextOnly = 0
let subtreeFallback = 0
let totalTextBytes = 0
const encoded = []
for (let index = 0; index < chapters.length; index += 1) {
	const chapter = chapters[index]
	// Собственный текст раздела: до следующего заголовка в порядке документа.
	const ownEnd = index + 1 < chapters.length ? positionOf(chapters[index + 1]) : null
	const start = positionOf(chapter)
	let text = textOfRange(start, ownEnd, chapter.title)
	let pagesEnd = ownEnd?.page ?? chapter.startPage ?? 1
	if (text.length < OWN_TEXT_MIN) {
		// У главы нет своего вступления — отдаём всё поддерево, чтобы раздел был непустым.
		const endIndex = subtreeEnd(index)
		const end = endIndex < chapters.length ? positionOf(chapters[endIndex]) : null
		const fallback = textOfRange(start, end, chapter.title)
		if (fallback.length >= text.length) {
			text = fallback
			pagesEnd = end?.page ?? chapter.startPage ?? 1
			subtreeFallback += 1
		}
	} else {
		ownTextOnly += 1
	}
	if (text.length === 0) emptyAfterFallback += 1
	const parts = splitParts(text)
	totalTextBytes += Buffer.byteLength(text)
	encoded.push({
		id: chapter.id,
		title: chapter.title,
		level: chapter.level,
		parent: chapter.parent,
		pages: [chapter.startPage ?? 1, pagesEnd],
		parts: parts.length,
		source: 'guide',
		text,
	})
}

const checkIds = new Set(encoded.map((chapter) => chapter.id))
if (checkIds.size !== encoded.length) throw new Error('duplicate chapter ids')
if (emptyAfterFallback > 0) throw new Error(`${emptyAfterFallback} chapters have empty text; fix extraction`)
const sumPartsText = encoded.every((chapter) => splitParts(chapter.text).join('') === chapter.text)
if (!sumPartsText) throw new Error('parts do not concatenate back to text')

const asset = {
	meta: {
		title: 'Integration of Trucks and Addons',
		lang: 'en',
		source: 'guide.pdf',
		version: '1.9.20',
		generatedAt: new Date().toISOString(),
		chapters: encoded.length,
	},
	chapters: encoded,
}

const json = JSON.stringify(asset)
await mkdir(path.dirname(OUT_PATH), { recursive: true })
await writeFile(OUT_PATH, gzipSync(Buffer.from(json, 'utf8'), { level: 9 }))
const gzSize = (await readFile(OUT_PATH)).length

console.log(JSON.stringify({
	pdfSections: chapters.length,
	assetChapters: encoded.length,
	assetBytes: gzSize,
	jsonBytes: Buffer.byteLength(json),
	textBytes: totalTextBytes,
	ownText: ownTextOnly,
	subtreeFallback,
	maxParts: Math.max(...encoded.map((chapter) => chapter.parts)),
	longestChapterBytes: Math.max(...encoded.map((chapter) => Buffer.byteLength(chapter.text))),
}, null, 2))
