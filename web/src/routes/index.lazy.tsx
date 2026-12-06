import { PodcastRows } from "@/components/podcast/PodcastRows";
import { Button } from "@/components/ui/button";
import { Page } from "@/components/ui/page";
import { EmptyState, ErrorState, SkeletonRows } from "@/components/ui/states";
import { useSession } from "@/hooks/useSession";
import { $cms, CMS_TENANT, recordToPodcast } from "@/lib/cms_client";
import { Link, createLazyFileRoute } from "@tanstack/react-router";

export const Route = createLazyFileRoute("/")({
	component: Index,
});

function Index() {
	const { isSignedIn } = useSession();
	const {
		data: records,
		isPending,
		isError,
		refetch,
	} = $cms.useQuery("get", "/t/{tenantId}/records/{collectionId}", {
		params: {
			path: { tenantId: CMS_TENANT, collectionId: "podcasts" },
		},
	});
	const podcasts = (records ?? []).map(recordToPodcast);

	return (
		<Page>
			<h1 className="sr-only">ポッドキャスト</h1>
			{isPending ? (
				<SkeletonRows />
			) : isError ? (
				<ErrorState title="番組を読み込めませんでした" onRetry={refetch} />
			) : podcasts.length === 0 ? (
				<EmptyState
					title="まだ番組がありません"
					action={
						isSignedIn && (
							<Button asChild>
								<Link to="/podcasts/new">番組を作る</Link>
							</Button>
						)
					}
				>
					マイページで番組を作ると、ここに並びます。
				</EmptyState>
			) : (
				<PodcastRows podcasts={podcasts} />
			)}
		</Page>
	);
}
