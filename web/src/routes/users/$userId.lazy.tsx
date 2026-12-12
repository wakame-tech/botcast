import { JobButton } from "@/components/job/JobButton";
import { JobList } from "@/components/job/JobList";
import { PodcastRows } from "@/components/podcast/PodcastRows";
import { Button } from "@/components/ui/button";
import { Page } from "@/components/ui/page";
import { EmptyState, ErrorState, SkeletonRows } from "@/components/ui/states";
import {
	GitHubTokenForm,
	LlmApiKeyForm,
} from "@/components/user/LlmApiKeyForm";
import { UserAvatar } from "@/components/user/UserIcon";
import { UserSettingsForm } from "@/components/user/UserSettingsForm";
import { CmsPlayButton } from "@/components/voice/VoiceAudio";
import { VoiceIcon } from "@/components/voice/VoiceIcon";
import { useSession } from "@/hooks/useSession";
import { useSkills } from "@/hooks/useSkills";
import { useVoices } from "@/hooks/useVoices";
import {
	$cms,
	CMS_TENANT,
	type Podcast,
	isScheduleRunnable,
	recordToPodcast,
	recordToScript,
} from "@/lib/cms_client";
import { cn } from "@/lib/utils";
import { Link, createLazyFileRoute } from "@tanstack/react-router";
import type { MyPageTab } from "./$userId";

export const Route = createLazyFileRoute("/users/$userId")({
	component: User,
});

const TABS: { tab: MyPageTab; label: string }[] = [
	{ tab: "podcasts", label: "番組" },
	{ tab: "scripts", label: "スクリプト" },
	{ tab: "voices", label: "声" },
	{ tab: "skills", label: "skill" },
	{ tab: "jobs", label: "ジョブ" },
	{ tab: "settings", label: "設定" },
];

/** 番組の一覧 (全員の番組から、このユーザーのものだけ) */
const usePodcastsOf = (userId: string) => {
	const query = $cms.useQuery("get", "/t/{tenantId}/records/{collectionId}", {
		params: { path: { tenantId: CMS_TENANT, collectionId: "podcasts" } },
	});
	// CMS の filter は data のフィールドが対象なので、所有者はここで絞る
	const podcasts = (query.data ?? [])
		.map(recordToPodcast)
		.filter((p) => p.owner_id === userId);
	return { ...query, podcasts };
};

function User() {
	const { userId } = Route.useParams();
	const session = useSession();
	if (session.userId !== userId) {
		return <OtherUser userId={userId} />;
	}
	return <MyPage userId={userId} />;
}

/** 他人のページ: その人の番組だけ */
function OtherUser({ userId }: { userId: string }) {
	const { podcasts, isPending, isError, refetch } = usePodcastsOf(userId);
	return (
		<Page>
			<div className="flex items-center gap-4">
				<UserAvatar userId={userId} size="3rem" />
				<h1 className="m-0 text-2xl font-semibold tracking-tight">番組</h1>
			</div>
			<div className="mt-8 border-t border-border">
				{isPending ? (
					<SkeletonRows />
				) : isError ? (
					<ErrorState title="番組を読み込めませんでした" onRetry={refetch} />
				) : podcasts.length === 0 ? (
					<EmptyState title="まだ番組がありません" />
				) : (
					<PodcastRows podcasts={podcasts} />
				)}
			</div>
		</Page>
	);
}

/** マイページ: タブで 番組 / スクリプト / 声 / skill / ジョブ / 設定 */
function MyPage({ userId }: { userId: string }) {
	const { tab = "podcasts" } = Route.useSearch();
	const { data: me } = $cms.useQuery("get", "/t/{tenantId}/users/me", {
		params: { path: { tenantId: CMS_TENANT } },
	});

	return (
		<Page>
			<div className="flex items-center gap-4">
				<UserAvatar userId={userId} size="3rem" />
				<h1 className="m-0 text-2xl font-semibold tracking-tight">
					{me?.name ?? "マイページ"}
				</h1>
			</div>
			<nav
				className="mt-8 flex gap-7 overflow-x-auto border-b border-border text-sm [scrollbar-width:none]"
				aria-label="マイページ"
			>
				{TABS.map((t) => (
					<Link
						key={t.tab}
						to="/users/$userId"
						params={{ userId }}
						search={{ tab: t.tab }}
						aria-current={tab === t.tab ? "page" : undefined}
						className={cn(
							"-mb-px shrink-0 border-b-2 pb-3",
							tab === t.tab
								? "border-brand font-medium text-foreground"
								: "border-transparent text-muted-foreground hover:text-foreground",
						)}
					>
						{t.label}
					</Link>
				))}
			</nav>
			<div className="mt-6">
				{tab === "podcasts" && <PodcastsTab userId={userId} />}
				{tab === "scripts" && <ScriptsTab userId={userId} />}
				{tab === "voices" && <VoicesTab />}
				{tab === "skills" && <SkillsTab />}
				{tab === "jobs" && <JobList />}
				{tab === "settings" && (
					<div className="grid max-w-xl gap-10">
						<UserSettingsForm />
						<div className="border-t border-border pt-8">
							<LlmApiKeyForm />
						</div>
						<div className="border-t border-border pt-8">
							<GitHubTokenForm />
						</div>
					</div>
				)}
			</div>
		</Page>
	);
}

/** 自動生成の一言 */
const scheduleSummary = (podcast: Podcast): string => {
	const schedule = podcast.schedule;
	if (!schedule?.enabled) return "自動生成はオフ";
	const how = schedule.generator === "llm" ? "LLM" : "スクリプト";
	return `自動で生成 (${how}、cron ${schedule.cron})`;
};

function PodcastsTab({ userId }: { userId: string }) {
	const { podcasts, isPending, isError, refetch } = usePodcastsOf(userId);
	return (
		<>
			<div className="flex justify-end">
				<Button asChild>
					<Link to="/podcasts/new">番組を作る</Link>
				</Button>
			</div>
			{isPending ? (
				<SkeletonRows />
			) : isError ? (
				<ErrorState title="番組を読み込めませんでした" onRetry={refetch} />
			) : podcasts.length === 0 ? (
				<EmptyState title="まだ番組がありません">
					番組を作ると、エピソードを作れるようになります。
				</EmptyState>
			) : (
				<ul className="m-0 mt-4 list-none divide-y divide-border p-0">
					{podcasts.map((podcast) => (
						<li
							key={podcast.id}
							className="flex flex-wrap items-center gap-x-5 gap-y-2 py-5"
						>
							<span className="w-8 shrink-0 text-2xl leading-none" aria-hidden>
								{podcast.icon}
							</span>
							<Link
								to="/podcasts/$podcastId/manage"
								params={{ podcastId: podcast.id }}
								className="group min-w-0 flex-1"
							>
								<span className="block font-medium group-hover:text-brand-ink">
									{podcast.title}
								</span>
								<span className="mt-0.5 block text-sm text-muted-foreground">
									{scheduleSummary(podcast)}
								</span>
							</Link>
							<JobButton
								label="エピソードを生成"
								args={{ type: "generateEpisode", podcastId: podcast.id }}
								disabled={!isScheduleRunnable(podcast.schedule)}
								disabledReason="番組の編集で、作り方 (スクリプトか LLM の指示) を設定すると生成できます"
							/>
							<Button asChild variant="ghost" size="sm">
								<Link
									to="/podcasts/$podcastId/edit"
									params={{ podcastId: podcast.id }}
								>
									編集
								</Link>
							</Button>
						</li>
					))}
				</ul>
			)}
		</>
	);
}

function ScriptsTab({ userId }: { userId: string }) {
	const { podcasts } = usePodcastsOf(userId);
	const {
		data: records,
		isPending,
		isError,
		refetch,
	} = $cms.useQuery("get", "/t/{tenantId}/records/{collectionId}", {
		params: { path: { tenantId: CMS_TENANT, collectionId: "scripts" } },
	});
	const scripts = (records ?? [])
		.map(recordToScript)
		.filter((s) => s.owner_id === userId);

	return (
		<>
			<div className="flex justify-end">
				<Button asChild>
					<Link to="/scripts/new">スクリプトを作る</Link>
				</Button>
			</div>
			{isPending ? (
				<SkeletonRows />
			) : isError ? (
				<ErrorState
					title="スクリプトを読み込めませんでした"
					onRetry={refetch}
				/>
			) : scripts.length === 0 ? (
				<EmptyState title="まだスクリプトがありません">
					スクリプトは、番組の自動生成で台本を作る Node.js のコードです。
				</EmptyState>
			) : (
				<ul className="m-0 mt-4 list-none divide-y divide-border p-0">
					{scripts.map((script) => {
						const usedBy = podcasts.filter(
							(p) => p.schedule?.script_id === script.id,
						);
						return (
							<li key={script.id}>
								<Link
									to="/scripts/$scriptId"
									params={{ scriptId: script.id }}
									className="group flex items-center gap-4 py-4"
								>
									<span className="min-w-0 flex-1">
										<span className="block font-medium group-hover:text-brand-ink">
											{script.title}
										</span>
										{script.description && (
											<span className="mt-0.5 block truncate text-sm text-muted-foreground">
												{script.description}
											</span>
										)}
									</span>
									<span className="shrink-0 text-sm text-muted-foreground">
										{usedBy.length > 0
											? `${usedBy.map((p) => p.title).join("、")}で使用`
											: "未使用"}
									</span>
								</Link>
							</li>
						);
					})}
				</ul>
			)}
		</>
	);
}

function VoicesTab() {
	const { list: voices, isPending } = useVoices();
	return (
		<>
			<div className="flex justify-end">
				<Button asChild>
					<Link to="/voices/new">声を作る</Link>
				</Button>
			</div>
			{isPending ? (
				<SkeletonRows />
			) : voices.length === 0 ? (
				<EmptyState title="まだ声がありません">
					声を作り、番組の配役に割り当てると、台本を読み上げられます。
				</EmptyState>
			) : (
				<ul className="m-0 mt-4 list-none divide-y divide-border p-0">
					{voices.map((voice) => (
						<li key={voice.id} className="flex items-center gap-4 py-4">
							<VoiceIcon
								file={voice.icon}
								name={voice.name}
								className="h-10 w-10"
							/>
							<Link
								to="/voices/$voiceId"
								params={{ voiceId: voice.id }}
								className="group min-w-0 flex-1"
							>
								<span className="block font-medium group-hover:text-brand-ink">
									{voice.name}
								</span>
								<span className="block text-sm text-muted-foreground">
									{voice.slug}、{voice.engine}
									{voice.ref_audio ? "、参照音声あり" : ""}
								</span>
							</Link>
							{voice.sample ? (
								<CmsPlayButton file={voice.sample} />
							) : (
								<span className="text-sm text-muted-foreground">試聴なし</span>
							)}
						</li>
					))}
				</ul>
			)}
		</>
	);
}

/** 自分の skill (LLM で台本を作るときの手引き。番組の「LLM の設定」で付ける) */
function SkillsTab() {
	const { list: skills, isPending } = useSkills();
	return (
		<>
			<div className="flex justify-end">
				<Button asChild>
					<Link to="/skills/new">skill を作る</Link>
				</Button>
			</div>
			{isPending ? (
				<SkeletonRows />
			) : skills.length === 0 ? (
				<EmptyState title="まだ skill がありません">
					番組の口調やコーナーの決まりなどを skill に書き、番組の編集画面の「LLM
					の設定」で付けると、LLM
					が台本を書くときに読みます。自分だけが読めます。
				</EmptyState>
			) : (
				<ul className="m-0 mt-4 list-none divide-y divide-border p-0">
					{skills.map((skill) => (
						<li key={skill.id} className="py-4">
							<Link
								to="/skills/$skillId"
								params={{ skillId: skill.id }}
								className="group block"
							>
								<span className="block font-mono font-medium group-hover:text-brand-ink">
									{skill.name}
								</span>
								<span className="block text-sm text-muted-foreground">
									{skill.description}
								</span>
							</Link>
						</li>
					))}
				</ul>
			)}
		</>
	);
}
