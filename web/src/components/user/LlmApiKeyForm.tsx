import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { $cms, CMS_TENANT } from "@/lib/cms_client";
import { useState } from "react";

/** CMS の秘密情報の名前（worker が台本生成で取り出すもの） */
const SECRET_NAME = "anthropic_api_key";

/**
 * 本人の LLM の API キー (BYOK)。CMS の `/me/secrets` に暗号化して保存する。
 * web から読めるのは末尾 4 文字と日時だけで、値は worker が台本生成のジョブで代理して取り出す
 */
export function LlmApiKeyForm() {
	const { data: secrets, refetch } = $cms.useQuery(
		"get",
		"/t/{tenantId}/me/secrets",
		{ params: { path: { tenantId: CMS_TENANT } } },
	);
	const putSecret = $cms.useMutation("put", "/t/{tenantId}/me/secrets/{name}");
	const deleteSecret = $cms.useMutation(
		"delete",
		"/t/{tenantId}/me/secrets/{name}",
	);

	const secret = secrets?.find((s) => s.name === SECRET_NAME);
	const [value, setValue] = useState("");
	const [message, setMessage] = useState<string | null>(null);
	const pending = putSecret.isPending || deleteSecret.isPending;
	const path = { tenantId: CMS_TENANT, name: SECRET_NAME };

	const handleSubmit = async (e: React.FormEvent) => {
		e.preventDefault();
		const trimmed = value.trim();
		if (!trimmed) return;
		setMessage(null);
		const ok = await putSecret
			.mutateAsync({ params: { path }, body: { value: trimmed } })
			.then(() => true)
			.catch(() => false);
		// 失敗しても入力した値は画面に残さない
		setValue("");
		setMessage(
			ok
				? "保存しました"
				: "保存に失敗しました（Anthropic のキーは sk-ant- で始まります）",
		);
		await refetch();
	};

	const handleDelete = async () => {
		if (!confirm("LLM の API キーを削除しますか？台本の生成ができなくなります"))
			return;
		setMessage(null);
		const ok = await deleteSecret
			.mutateAsync({ params: { path } })
			.then(() => true)
			.catch(() => false);
		setMessage(ok ? "削除しました" : "削除に失敗しました");
		await refetch();
	};

	return (
		<form onSubmit={handleSubmit} className="grid gap-3">
			<div className="grid gap-1.5">
				<span className="text-sm font-medium">Anthropic の API キー</span>
				{secret ? (
					<div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-sm">
						<span className="font-mono text-foreground/80">
							…{secret.last4}
						</span>
						<span className="text-muted-foreground">
							{new Date(secret.updated_at).toLocaleDateString()} に更新
						</span>
						{secret.last_used_at && (
							<span className="text-muted-foreground">
								{new Date(secret.last_used_at).toLocaleDateString()} に使用
							</span>
						)}
						<Button
							type="button"
							variant="destructive"
							size="sm"
							className="ml-auto"
							disabled={pending}
							onClick={handleDelete}
						>
							削除
						</Button>
					</div>
				) : (
					<span className="text-sm text-warn">
						未設定です。設定するまで台本の生成は失敗します。
					</span>
				)}
				<span className="text-xs text-muted-foreground">
					台本の生成に使います。費用はこのキーの持ち主に請求されます。キーはサーバーで暗号化して保存します。
				</span>
			</div>
			<div className="flex flex-wrap items-center gap-2">
				<Input
					type="password"
					autoComplete="off"
					name="anthropic_api_key"
					aria-label="新しい API キー"
					className="max-w-80"
					placeholder={secret ? "新しいキーで置き換える" : "sk-ant-…"}
					value={value}
					onChange={(e) => setValue(e.target.value)}
				/>
				<Button
					type="submit"
					variant="outline"
					disabled={pending || !value.trim()}
				>
					{secret ? "置き換える" : "保存"}
				</Button>
			</div>
			{message && (
				<span className="text-sm text-muted-foreground">{message}</span>
			)}
		</form>
	);
}
