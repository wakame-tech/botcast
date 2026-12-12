import {
	PodcastEditor,
	type PodcastEditorValues,
} from "@/components/podcast/PodcastEditor";
import { Button } from "@/components/ui/button";
import { PageTitle } from "@/components/ui/field";
import { Page } from "@/components/ui/page";
import { ErrorState, SkeletonRows } from "@/components/ui/states";
import { useSession } from "@/hooks/useSession";
import {
	$cms,
	CMS_TENANT,
	isOwner,
	recordToPodcast,
	toRecordData,
} from "@/lib/cms_client";
import { Link, createLazyFileRoute } from "@tanstack/react-router";
import { useState } from "react";

export const Route = createLazyFileRoute("/podcasts/$podcastId/edit")({
	component: EditPodcast,
});

export default function EditPodcast() {
	const { podcastId } = Route.useParams();
	const navigate = Route.useNavigate();
	const { userId } = useSession();
	const [error, setError] = useState<string | null>(null);
	const path = {
		tenantId: CMS_TENANT,
		collectionId: "podcasts",
		recordId: podcastId,
	};
	const {
		data: podcastRecord,
		isPending,
		isError,
		refetch,
	} = $cms.useQuery("get", "/t/{tenantId}/records/{collectionId}/{recordId}", {
		params: { path },
	});
	const updatePodcast = $cms.useMutation(
		"put",
		"/t/{tenantId}/records/{collectionId}/{recordId}",
	);
	const deletePodcast = $cms.useMutation(
		"delete",
		"/t/{tenantId}/records/{collectionId}/{recordId}",
	);

	if (isPending) {
		return (
			<Page width="narrow">
				<SkeletonRows />
			</Page>
		);
	}
	if (isError || !podcastRecord) {
		return (
			<Page width="narrow">
				<ErrorState title="番組を読み込めませんでした" onRetry={refetch} />
			</Page>
		);
	}

	const podcast = recordToPodcast(podcastRecord);
	const back = (
		<Link
			to="/podcasts/$podcastId/manage"
			params={{ podcastId }}
			className="hover:text-foreground"
		>
			{podcast.icon} {podcast.title}
		</Link>
	);

	if (!isOwner(podcast, userId)) {
		return (
			<Page width="narrow">
				<PageTitle back={back}>番組を編集</PageTitle>
				<p className="mt-6 text-sm text-muted-foreground">
					この番組は編集できません。
				</p>
			</Page>
		);
	}

	const handleSubmit = async ({
		schedule,
		skills,
		...values
	}: PodcastEditorValues) => {
		setError(null);
		// data は丸ごと置き換わるため、既存の値を保って更新する。
		// 自動生成・skill の差し替えを保存しないときは消す (skill は組み込みに戻る)
		const {
			schedule: _oldSchedule,
			skills: _oldSkills,
			...current
		} = (podcastRecord.data ?? {}) as Record<string, unknown>;
		const data = {
			...current,
			...values,
			...(schedule ? { schedule } : {}),
			...(skills ? { skills } : {}),
		};
		try {
			await updatePodcast.mutateAsync({
				params: { path },
				body: { data: toRecordData(data) },
			});
			navigate({ to: "/podcasts/$podcastId/manage", params: { podcastId } });
		} catch {
			setError("保存できませんでした");
		}
	};

	const handleDelete = async () => {
		if (!window.confirm(`「${podcast.title}」を削除します。元に戻せません。`)) {
			return;
		}
		try {
			await deletePodcast.mutateAsync({ params: { path } });
			if (userId) navigate({ to: "/users/$userId", params: { userId } });
		} catch {
			setError("削除できませんでした");
		}
	};

	return (
		<Page width="narrow">
			<PageTitle back={back}>番組を編集</PageTitle>
			<div className="mt-8">
				<PodcastEditor
					initial={podcast}
					submitLabel="保存"
					pending={updatePodcast.isPending}
					error={error}
					onSubmit={handleSubmit}
				/>
			</div>
			<div className="mt-14 border-t border-border pt-6">
				<Button
					type="button"
					variant="destructive"
					disabled={deletePodcast.isPending}
					onClick={handleDelete}
				>
					番組を削除
				</Button>
			</div>
		</Page>
	);
}
