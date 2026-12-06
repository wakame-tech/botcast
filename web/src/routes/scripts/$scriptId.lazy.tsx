import { JsonSchemaForm } from "@/components/JsonSchemaForm";
import {
	ScriptForm,
	type ScriptFormValues,
	toScriptData,
} from "@/components/script/ScriptForm";
import { Button } from "@/components/ui/button";
import { PageTitle } from "@/components/ui/field";
import { useSession } from "@/hooks/useSession";
import type { Section } from "@/lib/api_client";
import {
	$cms,
	CMS_TENANT,
	isOwner,
	recordToScript,
	toRecordData,
} from "@/lib/cms_client";
import { Link, createLazyFileRoute, useNavigate } from "@tanstack/react-router";
import { useState } from "react";

export const Route = createLazyFileRoute("/scripts/$scriptId")({
	component: Script,
});

/** 試し実行で渡す context (worker の GenerateEpisode と同じ形のサンプル値) */
const sampleContext = (args: Record<string, unknown>) => ({
	podcast: {
		id: "sample-podcast",
		title: "サンプル番組",
		icon: "",
		description: "試し実行用の番組",
		// 配役: 台本の speaker に書く別名 → 声の slug
		cast: { ホスト: "zundamon" },
	},
	previous_episode: {
		id: "sample-episode",
		title: "第1回",
		podcast_id: "sample-podcast",
		description: "",
		sections: [],
	},
	mails: [
		{
			id: "sample-mail-1",
			episode_id: "sample-episode",
			radio_name: "ラジオネーム テスト",
			body: "いつも楽しく聴いています。",
		},
		{
			id: "sample-mail-2",
			episode_id: "sample-episode",
			radio_name: "匿名希望",
			body: "次回のテーマを教えてください。",
		},
	],
	arguments: args,
});

/** 標準出力が `{ sections: [...] }` の JSON なら台本の section を取り出す */
const parseSections = (stdout: string | undefined): Section[] | undefined => {
	if (!stdout) {
		return undefined;
	}
	try {
		const v = JSON.parse(stdout) as { sections?: unknown };
		return Array.isArray(v?.sections) ? (v.sections as Section[]) : undefined;
	} catch {
		return undefined;
	}
};

const preClassName =
	"m-0 overflow-x-auto rounded-md bg-muted p-4 font-mono text-[13px] leading-6";

export function Script() {
	const navigate = useNavigate();
	const { scriptId } = Route.useParams();
	const { userId } = useSession();
	const { data: scriptRecord } = $cms.useQuery(
		"get",
		"/t/{tenantId}/records/{collectionId}/{recordId}",
		{
			params: {
				path: {
					tenantId: CMS_TENANT,
					collectionId: "scripts",
					recordId: scriptId,
				},
			},
		},
	);
	const [parameters, setParameters] = useState<Record<string, unknown>>({});
	const deleteScript = $cms.useMutation(
		"delete",
		"/t/{tenantId}/records/{collectionId}/{recordId}",
	);
	const updateScript = $cms.useMutation(
		"put",
		"/t/{tenantId}/records/{collectionId}/{recordId}",
	);
	const executeScript = $cms.useMutation("post", "/t/{tenantId}/scripts");
	const [executeError, setExecuteError] = useState<string>();
	const [saveState, setSaveState] = useState<
		{ ok: true } | { ok: false; error: string }
	>();

	if (!scriptRecord) {
		return null;
	}

	const script = recordToScript(scriptRecord);
	const owner = isOwner(script, userId);

	const handleDelete = async () => {
		if (!confirm(`「${script.title}」を削除しますか?`)) {
			return;
		}
		await deleteScript.mutateAsync({
			params: {
				path: {
					tenantId: CMS_TENANT,
					collectionId: "scripts",
					recordId: scriptId,
				},
			},
		});
		if (userId) {
			navigate({
				to: "/users/$userId",
				params: { userId },
				search: { tab: "scripts" },
			});
		} else {
			navigate({ to: "/" });
		}
	};

	const handleSave = async (values: ScriptFormValues) => {
		setSaveState(undefined);
		// フォームに無い既存の data があれば保ったまま更新する
		const current = (scriptRecord.data ?? {}) as Record<string, unknown>;
		try {
			await updateScript.mutateAsync({
				params: {
					path: {
						tenantId: CMS_TENANT,
						collectionId: "scripts",
						recordId: scriptId,
					},
				},
				body: {
					data: toRecordData({ ...current, ...toScriptData(values) }),
				},
			});
			setSaveState({ ok: true });
		} catch (e) {
			setSaveState({ ok: false, error: String(e) });
		}
	};

	const handleExecute = async (args: Record<string, unknown>) => {
		const context = sampleContext(args);
		setExecuteError(undefined);
		try {
			await executeScript.mutateAsync({
				params: { path: { tenantId: CMS_TENANT } },
				body: {
					language: "nodejs",
					code: `const context = ${JSON.stringify(context)};\n${script.template}`,
				},
			});
		} catch (e) {
			setExecuteError(String(e));
		}
	};

	const hasArguments =
		typeof script.arguments.properties === "object" &&
		script.arguments.properties !== null &&
		Object.keys(script.arguments.properties).length !== 0;
	const result = executeScript.data?.data;
	const sections = parseSections(result?.stdout);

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
				actions={
					owner && (
						<>
							<Button
								variant="destructive"
								onClick={handleDelete}
								disabled={deleteScript.isPending}
							>
								削除
							</Button>
							<Button
								type="submit"
								form="script-form"
								disabled={updateScript.isPending}
							>
								保存
							</Button>
						</>
					)
				}
			>
				{script.title}
			</PageTitle>

			{owner ? (
				<div className="mt-8">
					<ScriptForm
						id="script-form"
						hideSubmit
						values={{
							title: script.title,
							description: script.description,
							template: script.template,
							arguments: JSON.stringify(script.arguments, null, 2),
						}}
						onSubmit={handleSave}
					/>
					{updateScript.isPending && (
						<p className="mt-4 text-sm text-muted-foreground">保存中…</p>
					)}
					{saveState?.ok === true && (
						<p className="mt-4 text-sm text-muted-foreground">保存しました</p>
					)}
					{saveState?.ok === false && (
						<p className="mt-4 text-sm text-destructive">{saveState.error}</p>
					)}
				</div>
			) : (
				<div className="mt-6 grid gap-6">
					{script.description && (
						<p className="m-0 text-muted-foreground">{script.description}</p>
					)}
					<pre className={preClassName}>
						<code>{script.template}</code>
					</pre>
				</div>
			)}

			<section className="mt-10 border-t border-border pt-8">
				<h2 className="m-0 text-base font-semibold">試し実行</h2>
				<p className="mt-1 text-sm text-muted-foreground">
					サンプルの番組とお便り 2 通で動かします。保存はしません。
				</p>

				{hasArguments && (
					<div className="mt-4">
						<JsonSchemaForm
							schema={script.arguments}
							formData={parameters}
							hideSubmit
							onChange={(e) => setParameters(e)}
						/>
					</div>
				)}

				<div className="mt-4 flex items-center gap-3">
					<Button
						variant="outline"
						onClick={() => handleExecute(parameters)}
						disabled={executeScript.isPending}
					>
						実行
					</Button>
					{executeScript.isPending && (
						<span className="text-sm text-muted-foreground">実行中…</span>
					)}
				</div>

				{executeError && (
					<p className="mt-4 text-sm text-destructive">{executeError}</p>
				)}

				{result && (
					<div className="mt-6 grid gap-6 md:grid-cols-2">
						<div className="min-w-0">
							<h3 className="m-0 text-xs font-normal text-muted-foreground">
								台本
							</h3>
							{sections ? (
								<ol className="mt-2 grid list-none gap-3 p-0 text-sm">
									{sections.map((section, i) =>
										section.type === "Audio" ? (
											<li
												// biome-ignore lint/suspicious/noArrayIndexKey: 台本の順番がそのまま key
												key={i}
												className="text-muted-foreground"
											>
												♪ 音声
											</li>
										) : (
											<li
												// biome-ignore lint/suspicious/noArrayIndexKey: 台本の順番がそのまま key
												key={i}
											>
												<span className="block text-xs text-muted-foreground">
													{section.speaker}
												</span>
												<span className="whitespace-pre-wrap">
													{section.text}
												</span>
											</li>
										),
									)}
								</ol>
							) : (
								<p className="mt-2 text-sm text-muted-foreground">
									標準出力が sections を持つ JSON ではありません
								</p>
							)}
						</div>
						<div className="min-w-0">
							<h3 className="m-0 text-xs font-normal text-muted-foreground">
								標準出力
							</h3>
							<pre className="mt-2 mb-0 overflow-x-auto whitespace-pre-wrap rounded-md bg-muted p-3 font-mono text-xs leading-5">
								<code>{result.stdout}</code>
							</pre>
						</div>
						{result.error && (
							<div className="min-w-0 md:col-span-2">
								<h3 className="m-0 text-xs font-normal text-destructive">
									エラー
								</h3>
								<pre className="mt-2 mb-0 overflow-x-auto whitespace-pre-wrap rounded-md bg-muted p-3 font-mono text-xs leading-5 text-destructive">
									<code>{result.error}</code>
								</pre>
							</div>
						)}
					</div>
				)}
			</section>
		</main>
	);
}
