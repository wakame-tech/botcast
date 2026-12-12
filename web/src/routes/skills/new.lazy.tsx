import { SkillForm, type SkillInput } from "@/components/skill/SkillForm";
import { PageTitle } from "@/components/ui/field";
import { Page } from "@/components/ui/page";
import { useSession } from "@/hooks/useSession";
import { $cms, CMS_TENANT, toRecordData } from "@/lib/cms_client";
import { Link, createLazyFileRoute, useNavigate } from "@tanstack/react-router";
import { useState } from "react";

export const Route = createLazyFileRoute("/skills/new")({
	component: NewSkill,
});

function NewSkill() {
	const navigate = useNavigate();
	const { userId } = useSession();
	const [error, setError] = useState<string | null>(null);
	const create = $cms.useMutation(
		"post",
		"/t/{tenantId}/records/{collectionId}",
	);

	const handleSubmit = async (input: SkillInput) => {
		setError(null);
		try {
			await create.mutateAsync({
				params: { path: { tenantId: CMS_TENANT, collectionId: "skills" } },
				body: { data: toRecordData({ ...input }) },
			});
			if (userId)
				navigate({
					to: "/users/$userId",
					params: { userId },
					search: { tab: "skills" },
				});
		} catch {
			setError("保存できませんでした");
		}
	};

	return (
		<Page width="narrow">
			<PageTitle
				back={
					userId && (
						<Link
							to="/users/$userId"
							params={{ userId }}
							search={{ tab: "skills" }}
							className="hover:text-foreground"
						>
							マイページ
						</Link>
					)
				}
			>
				skill を作る
			</PageTitle>
			<p className="mt-2 text-sm text-muted-foreground">
				LLM で台本を作るときの手引きです。番組の編集画面の「LLM
				の設定」で番組に付けると使われます。自分だけが読めます。
			</p>
			<div className="mt-8">
				<SkillForm
					submitLabel="作る"
					pending={create.isPending}
					error={error}
					onSubmit={handleSubmit}
				/>
			</div>
		</Page>
	);
}
