import {
	ScriptForm,
	type ScriptFormValues,
	toScriptData,
} from "@/components/script/ScriptForm";
import { PageTitle } from "@/components/ui/field";
import { useSession } from "@/hooks/useSession";
import { $cms, CMS_TENANT, toRecordData } from "@/lib/cms_client";
import { Link, createLazyFileRoute, useNavigate } from "@tanstack/react-router";
import { useState } from "react";

export const Route = createLazyFileRoute("/scripts/new")({
	component: NewScript,
});

export function NewScript() {
	const navigate = useNavigate();
	const { userId } = useSession();
	const newScript = $cms.useMutation(
		"post",
		"/t/{tenantId}/records/{collectionId}",
	);
	const [error, setError] = useState<string>();

	const handleSubmit = async (values: ScriptFormValues) => {
		setError(undefined);
		try {
			const record = await newScript.mutateAsync({
				params: { path: { tenantId: CMS_TENANT, collectionId: "scripts" } },
				body: {
					data: toRecordData({
						...toScriptData(values),
					}),
				},
			});
			navigate({
				to: "/scripts/$scriptId",
				params: { scriptId: record.id },
			});
		} catch (e) {
			setError(String(e));
		}
	};

	return (
		<main className="mx-auto max-w-4xl px-6 pt-16 pb-32">
			<PageTitle
				back={
					userId && (
						<Link
							to="/users/$userId"
							params={{ userId }}
							search={{ tab: "scripts" }}
							className="hover:text-foreground"
						>
							マイページ
						</Link>
					)
				}
			>
				スクリプトを作る
			</PageTitle>
			<div className="mt-8">
				<ScriptForm
					onSubmit={handleSubmit}
					disabled={newScript.isPending}
					submitLabel="作る"
				/>
				{error && <p className="mt-4 text-sm text-destructive">{error}</p>}
			</div>
		</main>
	);
}
