import { pathKey, samePath } from '@/utilities/paths'
import { describe, expect, it } from 'vitest'

describe('pathKey', () => {
	it('не различает прямые и обратные слэши', () => {
		const document = 'C:\\data\\mainTemp\\[media]/classes\\trucks\\azov_5319.xml'
		const event = 'C:\\data\\mainTemp\\[media]\\classes\\trucks\\azov_5319.xml'

		expect(pathKey(document)).toBe(pathKey(event))
		expect(samePath(document, event)).toBe(true)
	})

	it('не различает регистр', () => {
		expect(samePath('C:\\Data\\Truck.XML', 'c:/data/truck.xml')).toBe(true)
	})

	it('различает разные файлы', () => {
		expect(samePath('C:\\data\\a.xml', 'C:\\data\\b.xml')).toBe(false)
	})
})
