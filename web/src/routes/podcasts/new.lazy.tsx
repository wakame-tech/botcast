import {
	PodcastEditor,
	type PodcastEditorValues,
	toPodcastData,
} from "@/components/podcast/PodcastEditor";
import { PageTitle } from "@/components/ui/field";
import { Page } from "@/components/ui/page";
import { useSession } from "@/hooks/useSession";
import { $cms, CMS_TENANT, toRecordData } from "@/lib/cms_client";
import {
	Link,
	Navigate,
	createLazyFileRoute,
	useNavigate,
} from "@tanstack/react-router";
import { useState } from "react";

export const Route = createLazyFileRoute("/podcasts/new")({
	component: NewPodcast,
});

export function NewPodcast() {
	const navigate = useNavigate();
	const { userId } = useSession();
	const [error, setError] = useState<string | null>(null);
	const newPodcast = $cms.useMutation(
		"post",
		"/t/{tenantId}/records/{collectionId}",
	);

	if (!userId) {
		return <Navigate to="/signin" />;
	}

	const handleSubmit = async (values: PodcastEditorValues) => {
		setError(null);
		try {
			const record = await newPodcast.mutateAsync({
				params: { path: { tenantId: CMS_TENANT, collectionId: "podcasts" } },
				body: { data: toRecordData(toPodcastData(values)) },
			});
			navigate({
				to: "/podcasts/$podcastId/manage",
				params: { podcastId: record.id },
			});
		} catch {
			setError("番組を作れませんでした");
		}
	};

	return (
		<Page width="narrow">
			<PageTitle
				back={
					<Link
						to="/users/$userId"
						params={{ userId }}
						className="hover:text-foreground"
					>
						マイページ
					</Link>
				}
			>
				番組を作る
			</PageTitle>
			<div className="mt-8">
				<PodcastEditor
					submitLabel="作る"
					pending={newPodcast.isPending}
					error={error}
					onSubmit={handleSubmit}
				/>
			</div>
		</Page>
	);
}
