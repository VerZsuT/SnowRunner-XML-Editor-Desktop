import { Lang, LOCALES, setTexts, T } from '@/utilities/localization'
import { describe, expect, it } from 'vitest'

/** Пути до листьев дерева локализации. */
function leafPaths(value: unknown, prefix = ''): string[] {
	if (typeof value !== 'object' || value === null) {
		return [prefix]
	}

	return Object.entries(value).flatMap(([key, child]) => leafPaths(child, prefix ? `${prefix}.${key}` : key))
}

/** Значение по пути до листа дерева локализации. */
function leafAt(locale: unknown, path: string): unknown {
	return path.split('.').reduce<unknown>((node, key) => (node as Record<string, unknown>)[key], locale)
}

/** Подписи полей редактора, которые раньше возвращали русские литералы. */
const FIELD_PATHS = [
	'dictionaries.wheels.damageCapacity',
	'dictionaries.wheels.radius',
	'dictionaries.wheels.width',
	'dictionaries.wheels.radiusRear',
	'dictionaries.wheels.widthRear',
	'dictionaries.wheel.mass',
	'dictionaries.wheel.radius',
	'dictionaries.wheel.width',
	'dictionaries.wheel.damageCapacity',
	'dictionaries.addonSocket.names',
	'dictionaries.addonSocket.namesBlock',
	'dictionaries.addonSocket.defaultAddon',
	'dictionaries.truckWheel.steeringCastor',
	'dictionaries.gearbox.minBreakFreq',
	'dictionaries.gearbox.maxBreakFreq',
	'dictionaries.suspension.wheelType',
	'dictionaries.suspensionSet.brokenWheelDamageMultiplier',
	'dictionaries.tire.mass',
	'dictionaries.tire.rearMassScale',
	'dictionaries.uiDesc.uiIcon328x458'
]

describe('локализация', () => {
	it('содержит одинаковый набор ключей во всех языках', () => {
		const reference = leafPaths(LOCALES[Lang.ru]).sort()

		for (const [lang, locale] of Object.entries(LOCALES)) {
			expect(leafPaths(locale).sort(), lang).toEqual(reference)
		}
	})

	it('не содержит пустых строк', () => {
		for (const [lang, locale] of Object.entries(LOCALES)) {
			for (const path of leafPaths(locale)) {
				const value = path.split('.').reduce<unknown>((node, key) => (node as Record<string, unknown>)[key], locale)

				if (typeof value === 'string') {
					expect(value.trim(), `${lang}.${path}`).not.toBe('')
				}
			}
		}
	})

	it('применяет язык к текущим текстам', () => {
		setTexts(Lang.en)

		expect(T.updateAlert.ignore).toBe('Ignore')
		expect(T.whatsNew.changes).toHaveLength(3)

		setTexts(Lang.ru)

		expect(T.updateAlert.ignore).toBe('Игнорировать')
		expect(T.lists.title).toBe('Список авто')
	})

	it('переводит подписи полей редактора', () => {
		for (const lang of [Lang.en, Lang.de, Lang.ch]) {
			for (const path of FIELD_PATHS) {
				const value = leafAt(LOCALES[lang], path)

				expect(typeof value, `${lang}.${path}`).toBe('string')
				expect(value, `${lang}.${path}`).not.toMatch(/[А-Яа-яЁё]/)
			}
		}

		for (const path of FIELD_PATHS) {
			const value = leafAt(LOCALES[Lang.ru], path)

			expect(typeof value, `ru.${path}`).toBe('string')
			expect((value as string).trim(), `ru.${path}`).not.toBe('')
			expect(value, `ru.${path}`).toMatch(/[А-Яа-яЁё]/)
		}
	})
})
