/** Ждёт, пока с момента started не пройдёт ms. */
export async function waitMinimum(started: number, ms: number): Promise<void> {
	const left = ms - (Date.now() - started)

	if (left > 0) {
		await new Promise<void>(resolve => {
			setTimeout(resolve, left)
		})
	}
}
