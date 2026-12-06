import { PauseIcon, PlayIcon } from "@/components/icons";
import { Page } from "@/components/ui/page";
import { EmptyState, ErrorState, SkeletonRows } from "@/components/ui/states";
import { usePlayer } from "@/hooks/usePlayer";
import {
	$cms,
	CMS_TENANT,
	type Episode,
	recordToEpisode,
	recordToPodcast,
} from "@/lib/cms_client";
import { formatEpisodeDate } from "@/lib/format";
import { cn } from "@/lib/utils";
import { createLazyFileRoute } from "@tanstack/react-router";
import { useEffect } from "react";

export const Route = createLazyFileRoute("/podcasts/$podcastId")({
	component: Podcast,
});

/** 番組の画面: アイコンとタイトル、その下はエピソードだけ。行を押すと再生 */
export function Podcast() {
	const { podcastId } = Route.useParams();
	const { episode: sharedEpisodeId } = Route.useSearch();
	const { state, toggleEpisode, setEpisode } = usePlayer();
	const {
		data: podcastRecord,
		isPending: podcastPending,
		isError: podcastError,
		refetch: refetchPodcast,
	} = $cms.useQuery("get", "/t/{tenantId}/records/{collectionId}/{recordId}", {
		params: {
			path: {
				tenantId: CMS_TENANT,
				collectionId: "podcasts",
				recordId: podcastId,
			},
		},
	});
	const {
		data: episodeRecords,
		isPending: episodesPending,
		isError: episodesError,
		refetch: refetchEpisodes,
	} = $cms.useQuery("get", "/t/{tenantId}/records/{collectionId}", {
		params: {
			path: { tenantId: CMS_TENANT, collectionId: "episodes" },
			query: {
				filter: [`podcast_id:eq:${podcastId}`],
				sort: "created_at",
				order: "desc",
			},
		},
	});
	const episodes = (episodeRecords ?? []).map(recordToEpisode);

	// 共有の URL (?episode=) で開いたら、そのエピソードをプレイヤーに入れる (再生はしない)
	const shared = episodes.find((e) => e.id === sharedEpisodeId);
	// biome-ignore lint/correctness/useExhaustiveDependencies: 見つかったときに 1 回だけ入れる
	useEffect(() => {
		if (shared && state.episode?.id !== shared.id) setEpisode(shared);
	}, [shared?.id]);

	if (podcastPending) {
		return (
			<Page>
				<div className="h-9 w-64 rounded bg-muted" />
				<div className="mt-10">
					<SkeletonRows />
				</div>
			</Page>
		);
	}
	if (podcastError || !podcastRecord) {
		return (
			<Page>
				<ErrorState
					title="番組を読み込めませんでした"
					onRetry={refetchPodcast}
				/>
			</Page>
		);
	}

	const podcast = recordToPodcast(podcastRecord);

	return (
		<Page>
			<h1 className="m-0 flex items-center gap-4 text-3xl font-semibold tracking-tight">
				<span className="text-4xl leading-none" aria-hidden>
					{podcast.icon}
				</span>
				<span className="min-w-0 break-words">{podcast.title}</span>
			</h1>

			<div className="mt-10">
				{episodesPending ? (
					<SkeletonRows />
				) : episodesError ? (
					<ErrorState
						title="エピソードを読み込めませんでした"
						onRetry={refetchEpisodes}
					/>
				) : episodes.length === 0 ? (
					<EmptyState title="まだエピソードがありません" />
				) : (
					<ul className="m-0 list-none divide-y divide-border border-t border-border p-0">
						{episodes.map((episode) => (
							<EpisodeRow
								key={episode.id}
								episode={episode}
								current={state.episode?.id === episode.id}
								playing={state.episode?.id === episode.id && state.isPlaying}
								onToggle={() => toggleEpisode(episode)}
							/>
						))}
					</ul>
				)}
			</div>
		</Page>
	);
}

function EpisodeRow({
	episode,
	current,
	playing,
	onToggle,
}: {
	episode: Episode;
	current: boolean;
	playing: boolean;
	onToggle: () => void;
}) {
	const playable = !!episode.audio_url;
	return (
		<li>
			<button
				type="button"
				className="group flex w-full items-center gap-4 border-0 bg-transparent py-4 text-left disabled:cursor-default"
				onClick={onToggle}
				disabled={!playable}
				aria-label={`${episode.title}を${playing ? "一時停止" : "再生"}`}
			>
				<span className="flex min-w-0 flex-1 flex-col gap-0.5 sm:flex-row sm:items-center sm:gap-4">
					<span className="shrink-0 text-xs tabular-nums text-muted-foreground sm:w-24 sm:text-sm">
						{formatEpisodeDate(episode.created_at)}
					</span>
					<span
						className={cn(
							"min-w-0 truncate font-medium",
							current && "text-brand-ink",
							!playable && "text-muted-foreground",
						)}
					>
						{episode.title}
					</span>
				</span>
				{!playable && <span className="h-9 w-9 shrink-0" aria-hidden />}
				{playable && (
					<span
						className={cn(
							"flex h-9 w-9 shrink-0 items-center justify-center rounded-full transition-colors",
							current
								? "bg-brand text-foreground"
								: "border border-input text-foreground/80 group-hover:border-brand group-hover:text-brand-ink",
						)}
					>
						{playing ? (
							<PauseIcon className="h-3.5 w-3.5" />
						) : (
							<PlayIcon className="h-3.5 w-3.5 translate-x-px" />
						)}
					</span>
				)}
			</button>
		</li>
	);
}
