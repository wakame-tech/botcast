import { NewEpisodeForm } from "@/components/episode/NewEpisodeForm";
import { MoreIcon } from "@/components/icons";
import { GenerateScriptForm } from "@/components/job/GenerateScriptForm";
import { JobButton } from "@/components/job/JobButton";
import { Button } from "@/components/ui/button";
import {
	DropdownMenu,
	DropdownMenuContent,
	DropdownMenuItem,
	DropdownMenuSeparator,
	DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { PageTitle } from "@/components/ui/field";
import { Page } from "@/components/ui/page";
import { EmptyState, ErrorState, SkeletonRows } from "@/components/ui/states";
import { usePlayer } from "@/hooks/usePlayer";
import { useSession } from "@/hooks/useSession";
import {
	$cms,
	CMS_TENANT,
	type Episode,
	isOwner,
	isScheduleRunnable,
	recordToEpisode,
	recordToPodcast,
} from "@/lib/cms_client";
import { formatEpisodeDate } from "@/lib/format";
import { cn } from "@/lib/utils";
import { useEnqueueJob } from "@/lib/worker_client";
import { Link, createLazyFileRoute } from "@tanstack/react-router";
import { useState } from "react";

export const Route = createLazyFileRoute("/podcasts/$podcastId/manage")({
	component: ManagePodcast,
});

/** エピソードの状態 (台本と音声の有無から) */
const statusOf = (episode: Episode): { label: string; done: boolean } => {
	if (episode.audio_url) return { label: "公開中", done: true };
	if (episode.sections.length > 0) return { label: "台本だけ", done: false };
	return { label: "台本なし", done: false };
};

/** 番組の持ち主の画面: エピソードの作成・作り直し・削除 */
function ManagePodcast() {
	const { podcastId } = Route.useParams();
	const { userId } = useSession();
	const [creating, setCreating] = useState(false);
	const [notice, setNotice] = useState<string | null>(null);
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

	if (podcastPending) {
		return (
			<Page>
				<SkeletonRows />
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
	const back = userId ? (
		<Link
			to="/users/$userId"
			params={{ userId }}
			className="hover:text-foreground"
		>
			マイページ
		</Link>
	) : null;
	const title = (
		<span className="flex items-center gap-3">
			<span aria-hidden>{podcast.icon}</span>
			<span className="min-w-0 break-words">{podcast.title}</span>
		</span>
	);

	if (!isOwner(podcast, userId)) {
		return (
			<Page>
				<PageTitle back={back}>{title}</PageTitle>
				<p className="mt-6 text-sm text-muted-foreground">
					この番組の持ち主だけが管理できます。
					<Link
						to="/podcasts/$podcastId"
						params={{ podcastId }}
						className="text-brand-ink"
					>
						番組を聴く
					</Link>
				</p>
			</Page>
		);
	}

	const done = (message: string) => {
		setNotice(message);
		refetchEpisodes();
	};

	return (
		<Page>
			<PageTitle
				back={back}
				actions={
					<div className="flex flex-wrap items-center gap-2">
						<Button asChild variant="ghost" size="sm">
							<Link to="/podcasts/$podcastId" params={{ podcastId }}>
								聴く
							</Link>
						</Button>
						<Button asChild variant="ghost" size="sm">
							<Link to="/podcasts/$podcastId/edit" params={{ podcastId }}>
								編集
							</Link>
						</Button>
						<JobButton
							label="自動の設定で生成"
							args={{ type: "generateEpisode", podcastId }}
							disabled={!isScheduleRunnable(podcast.schedule)}
							disabledReason="番組の編集で、作り方 (スクリプトか LLM の指示) を設定すると生成できます"
						/>
						<Button
							size="sm"
							onClick={() => setCreating(true)}
							disabled={creating}
						>
							エピソードを作る
						</Button>
					</div>
				}
			>
				{title}
			</PageTitle>

			{notice && (
				<output className="mt-6 block text-sm text-brand-ink">{notice}</output>
			)}

			{creating && (
				<section className="mt-8 border-t border-border pt-6">
					<h2 className="m-0 mb-5 text-base font-semibold">新しいエピソード</h2>
					<NewEpisodeForm
						podcastId={podcastId}
						onCancel={() => setCreating(false)}
						onCreated={(message) => {
							setCreating(false);
							done(message);
						}}
					/>
				</section>
			)}

			<div className="mt-8">
				{episodesPending ? (
					<SkeletonRows />
				) : episodesError ? (
					<ErrorState
						title="エピソードを読み込めませんでした"
						onRetry={refetchEpisodes}
					/>
				) : episodes.length === 0 ? (
					<EmptyState
						title="まだエピソードがありません"
						action={
							!creating && (
								<Button onClick={() => setCreating(true)}>
									エピソードを作る
								</Button>
							)
						}
					>
						台本の指示を書くと、LLM が台本と音声を作ります。
					</EmptyState>
				) : (
					<table className="w-full border-collapse text-sm">
						<thead>
							<tr className="border-b border-border text-left text-muted-foreground">
								<th className="w-28 py-2 pr-4 font-normal lt-sm:hidden">
									日付
								</th>
								<th className="py-2 pr-4 font-normal">タイトル</th>
								<th className="w-24 py-2 pr-4 font-normal lt-sm:hidden">
									状態
								</th>
								<th className="w-10 py-2">
									<span className="sr-only">操作</span>
								</th>
							</tr>
						</thead>
						<tbody>
							{episodes.map((episode) => (
								<EpisodeRow key={episode.id} episode={episode} onDone={done} />
							))}
						</tbody>
					</table>
				)}
			</div>
		</Page>
	);
}

function EpisodeRow({
	episode,
	onDone,
}: {
	episode: Episode;
	onDone: (message: string) => void;
}) {
	const { openEpisode } = usePlayer();
	const [regenerating, setRegenerating] = useState(false);
	const enqueue = useEnqueueJob();
	const deleteEpisode = $cms.useMutation(
		"delete",
		"/t/{tenantId}/records/{collectionId}/{recordId}",
	);
	const status = statusOf(episode);
	const hasScript = episode.sections.length > 0;

	const handleDelete = async () => {
		if (
			!window.confirm(
				`「${episode.title}」を削除します。台本と音声も消え、元に戻せません。`,
			)
		) {
			return;
		}
		await deleteEpisode
			.mutateAsync({
				params: {
					path: {
						tenantId: CMS_TENANT,
						collectionId: "episodes",
						recordId: episode.id,
					},
				},
			})
			.then(() => onDone("エピソードを削除しました"))
			.catch(() => onDone("エピソードを削除できませんでした"));
	};

	return (
		<>
			<tr className="border-b border-border">
				<td className="py-3 pr-4 tabular-nums text-muted-foreground lt-sm:hidden">
					{formatEpisodeDate(episode.created_at)}
				</td>
				<td className="py-3 pr-4">
					<span className="block font-medium">{episode.title}</span>
					<span className="mt-0.5 flex gap-3 text-xs text-muted-foreground sm:hidden">
						<span className="tabular-nums">
							{formatEpisodeDate(episode.created_at)}
						</span>
						<span>{status.label}</span>
					</span>
				</td>
				<td
					className={cn(
						"py-3 pr-4 lt-sm:hidden",
						status.done ? "text-foreground" : "text-muted-foreground",
					)}
				>
					{status.label}
				</td>
				<td className="py-1.5 text-right">
					<DropdownMenu>
						<DropdownMenuTrigger asChild>
							<Button
								variant="ghost"
								size="icon"
								aria-label={`${episode.title}の操作`}
							>
								<MoreIcon className="h-4 w-4" />
							</Button>
						</DropdownMenuTrigger>
						<DropdownMenuContent align="end">
							<DropdownMenuItem
								disabled={!hasScript}
								onSelect={() => openEpisode(episode, "script")}
							>
								台本を見る
							</DropdownMenuItem>
							<DropdownMenuItem onSelect={() => setRegenerating(true)}>
								台本を作り直す
							</DropdownMenuItem>
							<DropdownMenuItem
								disabled={!hasScript || enqueue.isPending}
								onSelect={() =>
									enqueue.mutate(
										{ type: "generateAudio", episodeId: episode.id },
										{
											onSuccess: () => onDone("音声の生成を始めました"),
											onError: () => onDone("音声の生成を始められませんでした"),
										},
									)
								}
							>
								音声を作り直す
							</DropdownMenuItem>
							<DropdownMenuSeparator />
							<DropdownMenuItem
								className="text-destructive"
								onSelect={handleDelete}
							>
								削除
							</DropdownMenuItem>
						</DropdownMenuContent>
					</DropdownMenu>
				</td>
			</tr>
			{regenerating && (
				<tr className="border-b border-border">
					<td className="lt-sm:hidden" />
					<td colSpan={3} className="py-4 pr-4">
						<GenerateScriptForm
							episodeId={episode.id}
							onCancel={() => setRegenerating(false)}
							onDone={(message) => {
								setRegenerating(false);
								onDone(message);
							}}
						/>
					</td>
				</tr>
			)}
		</>
	);
}
