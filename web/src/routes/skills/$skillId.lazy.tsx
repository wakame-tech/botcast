import { SkillForm, type SkillInput } from "@/components/skill/SkillForm";
import { Button } from "@/components/ui/button";
import { PageTitle } from "@/components/ui/field";
import { Page } from "@/components/ui/page";
import { useSession } from "@/hooks/useSession";
import {
	$cms,
	CMS_TENANT,
	type SkillSource,
	recordToPodcast,
	recordToSkill,
	toRecordData,
} from "@/lib/cms_client";
import { Link, createLazyFileRoute, useNavigate } from "@tanstack/react-router";
import { useState } from "react";

export const Route = createLazyFileRoute("/skills/$skillId")({
	component: SkillDetail,
});

function SkillDetail() {
	const navigate = useNavigate();
	const { skillId } = Route.useParams();
	const { userId } = useSession();
	const [error, setError] = useState<string | null>(null);
	const path = {
		tenantId: CMS_TENANT,
		collectionId: "skills",
		recordId: skillId,
	};
	const { data: record, isError } = $cms.useQuery(
		"get",
		"/t/{tenantId}/records/{collectionId}/{recordId}",
		{ params: { path } },
	);
	const { data: podcastRecords } = $cms.useQuery(
		"get",
		"/t/{tenantId}/records/{collectionId}",
		{ params: { path: { tenantId: CMS_TENANT, collectionId: "podcasts" } } },
	);
	const update = $cms.useMutation(
		"put",
		"/t/{tenantId}/records/{collectionId}/{recordId}",
	);
	const remove = $cms.useMutation(
		"delete",
		"/t/{tenantId}/records/{collectionId}/{recordId}",
	);

	const back = userId && (
		<Link
			to="/users/$userId"
			params={{ userId }}
			search={{ tab: "skills" }}
			className="hover:text-foreground"
		>
			マイページ
		</Link>
	);
	if (isError) {
		return (
			<Page width="narrow">
				<PageTitle back={back}>skill</PageTitle>
				<p className="mt-6 text-sm text-muted-foreground">
					この skill は見つからないか、読めません。
				</p>
			</Page>
		);
	}
	if (!record) return null;
	const skill = recordToSkill(record);
	// この skill を使っている自分の番組 (消すと台本の生成が失敗する)
	const usedIn = (podcastRecords ?? [])
		.map(recordToPodcast)
		.filter(
			(p) =>
				p.owner_id === userId &&
				(p.skills ?? []).some(
					(s: SkillSource) => s.source === "cms" && s.skill_id === skill.id,
				),
		);

	const handleSubmit = async (input: SkillInput) => {
		setError(null);
		try {
			await update.mutateAsync({
				params: { path },
				body: { data: toRecordData({ ...input }) },
			});
			setError(null);
		} catch {
			setError("保存できませんでした");
		}
	};

	const handleDelete = async () => {
		const warning =
			usedIn.length > 0
				? `\n${usedIn.map((p) => `「${p.title}」`).join("")}で使っています。消すとその番組の台本の生成が失敗します。`
				: "";
		if (!window.confirm(`skill「${skill.name}」を削除します。${warning}`))
			return;
		try {
			await remove.mutateAsync({ params: { path } });
			if (userId)
				navigate({
					to: "/users/$userId",
					params: { userId },
					search: { tab: "skills" },
				});
		} catch {
			setError("削除できませんでした");
		}
	};

	return (
		<Page width="narrow">
			<PageTitle back={back}>
				<span className="font-mono">{skill.name}</span>
			</PageTitle>
			{usedIn.length > 0 && (
				<p className="mt-2 text-sm text-muted-foreground">
					使っている番組:{" "}
					{usedIn.map((p, i) => (
						<span key={p.id}>
							{i > 0 && "、"}
							<Link
								to="/podcasts/$podcastId/edit"
								params={{ podcastId: p.id }}
								className="underline-offset-4 hover:underline"
							>
								{p.title}
							</Link>
						</span>
					))}
				</p>
			)}
			<div className="mt-8">
				<SkillForm
					key={record.id}
					initial={skill}
					submitLabel="保存"
					pending={update.isPending}
					error={error}
					onSubmit={handleSubmit}
				/>
			</div>
			<div className="mt-14 border-t border-border pt-6">
				<Button
					type="button"
					variant="destructive"
					disabled={remove.isPending}
					onClick={handleDelete}
				>
					この skill を削除
				</Button>
			</div>
		</Page>
	);
}
