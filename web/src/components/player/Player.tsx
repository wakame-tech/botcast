import {
	ChevronDownIcon,
	CommentIcon,
	PauseIcon,
	PlayIcon,
	ScriptIcon,
} from "@/components/icons";
import { useCmsFileUrl } from "@/hooks/useCmsFileUrl";
import { type PlayerPanel, usePlayer } from "@/hooks/usePlayer";
import { formatClock, formatMmss } from "@/lib/format";
import { cn } from "@/lib/utils";
import { MailsPanel } from "./MailsPanel";
import { ScriptPanel } from "./ScriptPanel";

const PANELS: { panel: PlayerPanel; label: string; Icon: typeof ScriptIcon }[] =
	[
		{ panel: "script", label: "台本", Icon: ScriptIcon },
		{ panel: "mails", label: "お便り", Icon: CommentIcon },
	];

/**
 * 画面の下に浮くプレイヤー。エピソードが入っているときだけ出す。
 * 台本・お便りのボタンで上に伸び、スマホでは画面いっぱいのシートになる
 */
export function Player() {
	const { state, playOrPause, playFrom, togglePanel, render } = usePlayer();
	const episode = state.episode;
	const audioUrl = useCmsFileUrl(episode?.audio_url);

	if (!episode) {
		return null;
	}

	const duration = episode.duration_sec ?? 0;
	const progress = duration > 0 ? Math.min(state.seconds / duration, 1) : 0;
	const canPlay = !!episode.audio_url;
	const expanded = state.panel !== null;

	const seek = (e: React.MouseEvent<HTMLButtonElement>) => {
		if (!duration) return;
		const rect = e.currentTarget.getBoundingClientRect();
		playFrom(episode, ((e.clientX - rect.left) / rect.width) * duration);
	};

	const playButton = (
		<button
			type="button"
			className="flex h-10 w-10 shrink-0 items-center justify-center rounded-full border-0 bg-brand text-foreground transition-transform active:scale-95 disabled:bg-white/15 disabled:text-white/40"
			disabled={!canPlay}
			onClick={() => playOrPause()}
			aria-label={state.isPlaying ? "一時停止" : "再生"}
		>
			{state.isPlaying ? (
				<PauseIcon className="h-4 w-4" />
			) : (
				<PlayIcon className="h-4 w-4 translate-x-px" />
			)}
		</button>
	);

	const panelButtons = (size: "bar" | "header") =>
		PANELS.map(({ panel, label, Icon }) => (
			<button
				key={panel}
				type="button"
				className={cn(
					"flex shrink-0 items-center justify-center rounded-full border-0 bg-transparent text-white/75 transition-colors hover:bg-white/10 hover:text-white",
					size === "bar" ? "h-10 w-10" : "h-9 w-9",
					state.panel === panel && "bg-white/10 text-white",
				)}
				aria-label={label}
				aria-pressed={state.panel === panel}
				onClick={() => togglePanel(panel)}
			>
				<Icon className="h-5 w-5" />
			</button>
		));

	return (
		<div
			className={cn(
				"pointer-events-none fixed inset-x-0 bottom-4 z-40 px-3 sm:bottom-6",
				expanded && "lt-sm:inset-0 lt-sm:bottom-0 lt-sm:p-0",
			)}
		>
			<div
				className={cn(
					"pointer-events-auto mx-auto flex max-w-xl flex-col overflow-hidden bg-foreground text-white",
					expanded
						? "max-h-[min(40rem,calc(100vh-3rem))] rounded-3xl lt-sm:h-full lt-sm:max-h-none lt-sm:rounded-none"
						: "rounded-full",
				)}
			>
				{expanded && (
					<>
						<div className="flex items-center gap-1 px-3 pt-3">
							{panelButtons("header")}
							<button
								type="button"
								className="ml-auto flex h-9 w-9 items-center justify-center rounded-full border-0 bg-transparent text-white/60 hover:bg-white/10 hover:text-white"
								aria-label="閉じる"
								onClick={() => togglePanel(null)}
							>
								<ChevronDownIcon className="h-4 w-4" />
							</button>
						</div>
						<div className="min-h-0 flex-1 overflow-y-auto">
							{state.panel === "script" ? (
								<ScriptPanel episode={episode} />
							) : (
								<MailsPanel episodeId={episode.id} />
							)}
						</div>
					</>
				)}

				<div
					className={cn(
						"flex h-14 shrink-0 items-center gap-3 pl-2",
						expanded ? "h-16 border-t border-white/10 pr-5" : "pr-2",
					)}
				>
					{playButton}
					<div className="min-w-0 flex-1">
						<p className="m-0 truncate text-sm font-medium">{episode.title}</p>
						<div className="mt-1.5 flex items-center gap-2">
							<button
								type="button"
								className="relative h-3 flex-1 cursor-pointer border-0 bg-transparent p-0"
								onClick={seek}
								disabled={!canPlay || !duration}
								aria-label="再生位置"
							>
								<span className="absolute inset-x-0 top-1/2 block h-0.5 -translate-y-1/2 rounded-full bg-white/15">
									<span
										className="block h-full rounded-full bg-brand"
										style={{ width: `${progress * 100}%` }}
									/>
								</span>
							</button>
							<span className="shrink-0 text-[11px] tabular-nums text-white/60">
								{formatClock(state.seconds)} / {formatMmss(duration)}
							</span>
						</div>
					</div>
					{!expanded && panelButtons("bar")}
				</div>
			</div>
			<div className="hidden">{render(audioUrl)}</div>
		</div>
	);
}
