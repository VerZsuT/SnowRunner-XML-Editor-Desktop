import { Button, List, Modal, Space, Typography } from 'antd'
import './external-change.scss'

/** Файл, изменённый вне редактора. */
export interface ExternalChangeFile {
	/** Имя документа без расширения. */
	name: string

	/** Путь к файлу на диске. */
	path: string
}

/** Параметры окна внешнего изменения. */
export interface ExternalChangeDialogProps {
	/** Окно открыто. */
	open: boolean

	/** Изменённые файлы с несохранёнными правками. */
	files: ExternalChangeFile[]

	/** Тексты окна: секция `editor.externalChange`. */
	texts: {
		title: string
		text: string
		reload: string
		keep: string
		files: string
	}

	/** Перечитать файлы с диска: правки документа теряются. */
	onReload(): void

	/** Оставить правки в памяти: события этих путей игнорируются. */
	onKeep(): void
}

/**
 * Окно «Файл изменён вне редактора».
 *
 * Решение принимается для всех изменённых файлов сразу: пофайловый выбор
 * усложнил бы окно, а правки обычно делают одним внешним действием.
 */
export function ExternalChangeDialog({
	open,
	files,
	texts,
	onReload,
	onKeep
}: ExternalChangeDialogProps) {
	return (
		<Modal
			open={open}
			title={texts.title}
			width={520}
			centered
			closable={false}
			keyboard={false}
			destroyOnHidden
			mask={{ closable: false }}
			footer={(
				<Space>
					<Button onClick={onKeep}>{texts.keep}</Button>
					<Button type="primary" danger onClick={onReload}>{texts.reload}</Button>
				</Space>
			)}
		>
			<p>{texts.text}</p>
			<Typography.Text strong>{texts.files}</Typography.Text>
			<List
				className="external-change-list"
				size="small"
				dataSource={files}
				rowKey={file => file.path}
				renderItem={file => (
					<List.Item>
						<span className="external-change-name">{file.name}</span>
						<span className="external-change-path" title={file.path}>{file.path}</span>
					</List.Item>
				)}
			/>
		</Modal>
	)
}
