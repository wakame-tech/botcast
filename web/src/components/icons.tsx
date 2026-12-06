/** 画面で使う小さなアイコン (currentColor で描く) */
type IconProps = { className?: string };

export const PlayIcon = ({ className }: IconProps) => (
	<svg viewBox="0 0 24 24" className={className} aria-hidden="true">
		<path fill="currentColor" d="M8 5v14l11-7z" />
	</svg>
);

export const PauseIcon = ({ className }: IconProps) => (
	<svg viewBox="0 0 24 24" className={className} aria-hidden="true">
		<path fill="currentColor" d="M7 5h4v14H7zM13 5h4v14h-4z" />
	</svg>
);

/** 原稿 (台本) */
export const ScriptIcon = ({ className }: IconProps) => (
	<svg viewBox="0 0 24 24" className={className} aria-hidden="true">
		<g
			fill="none"
			stroke="currentColor"
			strokeWidth="1.8"
			strokeLinecap="round"
			strokeLinejoin="round"
		>
			<path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z" />
			<path d="M14 3v5h5M9 13h6M9 17h4" />
		</g>
	</svg>
);

/** コメント (お便り) */
export const CommentIcon = ({ className }: IconProps) => (
	<svg viewBox="0 0 24 24" className={className} aria-hidden="true">
		<path
			fill="none"
			stroke="currentColor"
			strokeWidth="1.8"
			strokeLinejoin="round"
			d="M4 5h16v11H9l-5 4z"
		/>
	</svg>
);

export const ChevronDownIcon = ({ className }: IconProps) => (
	<svg viewBox="0 0 24 24" className={className} aria-hidden="true">
		<path
			fill="none"
			stroke="currentColor"
			strokeWidth="2"
			strokeLinecap="round"
			d="M6 9l6 6 6-6"
		/>
	</svg>
);

export const MoreIcon = ({ className }: IconProps) => (
	<svg viewBox="0 0 24 24" className={className} aria-hidden="true">
		<g fill="currentColor">
			<circle cx="5" cy="12" r="1.6" />
			<circle cx="12" cy="12" r="1.6" />
			<circle cx="19" cy="12" r="1.6" />
		</g>
	</svg>
);
