import { createFileRoute } from "@tanstack/react-router";

/** マイページのタブ (`?tab=`) */
export const MY_PAGE_TABS = [
	"podcasts",
	"scripts",
	"voices",
	"skills",
	"jobs",
	"settings",
] as const;
export type MyPageTab = (typeof MY_PAGE_TABS)[number];

export const Route = createFileRoute("/users/$userId")({
	validateSearch: (search: Record<string, unknown>): { tab?: MyPageTab } =>
		MY_PAGE_TABS.includes(search.tab as MyPageTab)
			? { tab: search.tab as MyPageTab }
			: {},
});
