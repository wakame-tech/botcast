import { Navigate, createLazyFileRoute } from "@tanstack/react-router";

export const Route = createLazyFileRoute(
	"/podcasts/$podcastId/episodes/$episodeId",
)({
	component: EpisodeRedirect,
});

/** エピソードの画面は無くした。以前の URL は番組の画面でそのエピソードを開く */
function EpisodeRedirect() {
	const { podcastId, episodeId } = Route.useParams();
	return (
		<Navigate
			to="/podcasts/$podcastId"
			params={{ podcastId }}
			search={{ episode: episodeId }}
			replace
		/>
	);
}
