import { createFileRoute } from "@tanstack/react-router";

/** `?episode=<id>` で開くと、そのエピソードをプレイヤーに入れる (共有用の URL) */
export const Route = createFileRoute("/podcasts/$podcastId")({
	validateSearch: (search: Record<string, unknown>): { episode?: string } =>
		typeof search.episode === "string" ? { episode: search.episode } : {},
});
