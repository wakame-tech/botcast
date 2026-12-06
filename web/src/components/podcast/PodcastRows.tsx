import type { Podcast } from "@/lib/cms_client";
import { Link } from "@tanstack/react-router";

/** 番組の一覧 (アイコン、タイトル、説明)。行を押すと番組の画面へ */
export function PodcastRows({ podcasts }: { podcasts: Podcast[] }) {
	return (
		<ul className="m-0 list-none divide-y divide-border p-0">
			{podcasts.map((podcast) => (
				<li key={podcast.id}>
					<Link
						to="/podcasts/$podcastId"
						params={{ podcastId: podcast.id }}
						className="group flex items-center gap-5 py-5"
					>
						<span className="w-8 shrink-0 text-2xl leading-none" aria-hidden>
							{podcast.icon}
						</span>
						<span className="min-w-0 flex-1">
							<span className="block font-medium group-hover:text-brand-ink">
								{podcast.title}
							</span>
							{podcast.description && (
								<span className="mt-0.5 block truncate text-sm text-muted-foreground">
									{podcast.description}
								</span>
							)}
						</span>
					</Link>
				</li>
			))}
		</ul>
	);
}
