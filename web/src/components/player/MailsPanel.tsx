import { useSession } from "@/hooks/useSession";
import { $cms, CMS_TENANT, recordToMail, toRecordData } from "@/lib/cms_client";
import { Link } from "@tanstack/react-router";
import { useState } from "react";

/** プレイヤーの中の入力欄 (暗い地の上) */
const darkField =
	"w-full rounded-md border border-white/15 bg-white/5 px-3 text-sm text-white placeholder:text-white/40";

/** プレイヤーのお便り: 一覧と、押すと開く投稿欄 */
export function MailsPanel({ episodeId }: { episodeId: string }) {
	const { isSignedIn } = useSession();
	const [open, setOpen] = useState(false);
	const [radioName, setRadioName] = useState("");
	const [body, setBody] = useState("");
	const [error, setError] = useState<string | null>(null);
	const {
		data: records,
		isPending,
		isError,
		refetch,
	} = $cms.useQuery("get", "/t/{tenantId}/records/{collectionId}", {
		params: {
			path: { tenantId: CMS_TENANT, collectionId: "mails" },
			query: {
				filter: [`episode_id:eq:${episodeId}`],
				sort: "created_at",
				order: "desc",
			},
		},
	});
	const createMail = $cms.useMutation(
		"post",
		"/t/{tenantId}/records/{collectionId}",
	);
	const mails = (records ?? []).map(recordToMail);

	const handleSubmit = async (e: React.FormEvent) => {
		e.preventDefault();
		setError(null);
		const ok = await createMail
			.mutateAsync({
				params: { path: { tenantId: CMS_TENANT, collectionId: "mails" } },
				body: {
					data: toRecordData({
						episode_id: episodeId,
						radio_name: radioName,
						body,
					}),
				},
			})
			.then(() => true)
			.catch(() => false);
		if (!ok) {
			setError("送れませんでした。もう一度お試しください。");
			return;
		}
		setBody("");
		setOpen(false);
		await refetch();
	};

	return (
		<div className="px-5 py-4">
			{open ? (
				<form onSubmit={handleSubmit} className="grid gap-3">
					<input
						className={`${darkField} h-9 max-w-56`}
						placeholder="ラジオネーム"
						aria-label="ラジオネーム"
						name="radio_name"
						value={radioName}
						onChange={(e) => setRadioName(e.target.value)}
						required
					/>
					<textarea
						className={`${darkField} min-h-20 py-2`}
						placeholder="この回へのお便り"
						aria-label="お便り"
						name="body"
						value={body}
						onChange={(e) => setBody(e.target.value)}
						required
					/>
					<div className="flex items-center gap-2">
						<button
							type="submit"
							disabled={createMail.isPending}
							className="h-9 rounded-full bg-background px-4 text-sm font-medium text-foreground disabled:opacity-55"
						>
							送る
						</button>
						<button
							type="button"
							onClick={() => setOpen(false)}
							className="h-9 rounded-full px-3 text-sm text-white/70 hover:bg-white/10"
						>
							やめる
						</button>
						{error && <span className="text-sm text-red-300">{error}</span>}
					</div>
				</form>
			) : isSignedIn ? (
				<button
					type="button"
					onClick={() => setOpen(true)}
					className="h-9 rounded-full bg-background px-4 text-sm font-medium text-foreground"
				>
					お便りを送る
				</button>
			) : (
				<Link
					to="/signin"
					className="inline-flex h-9 items-center rounded-full bg-background px-4 text-sm font-medium text-foreground"
				>
					サインインしてお便りを送る
				</Link>
			)}

			{isPending ? (
				<p className="mt-5 text-sm text-white/60">読み込み中…</p>
			) : isError ? (
				<p className="mt-5 text-sm text-white/70">
					お便りを読み込めませんでした。
				</p>
			) : mails.length === 0 ? (
				<p className="mt-5 text-sm text-white/70">まだお便りはありません。</p>
			) : (
				<ul className="m-0 mt-5 list-none space-y-5 p-0 text-sm leading-6">
					{mails.map((mail) => (
						<li key={mail.id}>
							<p className="m-0 text-xs text-white/50">{mail.radio_name}</p>
							<p className="m-0 mt-0.5 whitespace-pre-wrap">{mail.body}</p>
						</li>
					))}
				</ul>
			)}
		</div>
	);
}
