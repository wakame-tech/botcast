import { Button } from "@/components/ui/button";
import { Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { $cms, CMS_TENANT, toRecordData } from "@/lib/cms_client";
import { useEnqueueJob } from "@/lib/job_client";
import { useState } from "react";

interface NewEpisodeFormProps {
	podcastId: string;
	/** 作れたら (ジョブの投入に失敗しても) 呼ぶ */
	onCreated: (message: string) => void;
	onCancel: () => void;
}

/** 番組にエピソードを作り、台本生成 (任意で音声生成まで) のジョブを投入する */
export function NewEpisodeForm({
	podcastId,
	onCreated,
	onCancel,
}: NewEpisodeFormProps) {
	const [title, setTitle] = useState("");
	const [prompt, setPrompt] = useState("");
	const [generateAudio, setGenerateAudio] = useState(true);
	const createEpisode = $cms.useMutation(
		"post",
		"/t/{tenantId}/records/{collectionId}",
	);
	const enqueue = useEnqueueJob();
	const [error, setError] = useState<string | null>(null);
	const pending = createEpisode.isPending || enqueue.isPending;

	const handleSubmit = async (e: React.FormEvent) => {
		e.preventDefault();
		setError(null);
		const record = await createEpisode
			.mutateAsync({
				params: { path: { tenantId: CMS_TENANT, collectionId: "episodes" } },
				body: {
					data: toRecordData({ title, podcast_id: podcastId, sections: [] }),
				},
			})
			.catch(() => null);
		if (!record) {
			setError("エピソードを作れませんでした");
			return;
		}
		// 投入に失敗してもエピソードはできているので、一覧の「台本を作り直す」でやり直せる
		const queued = await enqueue
			.mutateAsync({
				type: "generateScript",
				episodeId: record.id,
				prompt,
				generateAudio,
			})
			.then(() => true)
			.catch(() => false);
		onCreated(
			queued
				? "エピソードを作り、台本の生成を始めました"
				: "エピソードを作りましたが、台本の生成を始められませんでした",
		);
	};

	return (
		<form onSubmit={handleSubmit} className="grid max-w-xl gap-5">
			<Field label="タイトル" htmlFor="episode-title">
				<Input
					id="episode-title"
					value={title}
					onChange={(e) => setTitle(e.target.value)}
					required
				/>
			</Field>
			<Field
				label="台本の指示 (任意)"
				htmlFor="episode-prompt"
				hint="空なら番組の題名・説明と skill に沿って書きます"
			>
				<Textarea
					id="episode-prompt"
					className="min-h-28"
					value={prompt}
					onChange={(e) => setPrompt(e.target.value)}
				/>
			</Field>
			<label className="flex items-center gap-2 text-sm">
				<input
					type="checkbox"
					className="h-4 w-4 accent-[#14b8a6]"
					checked={generateAudio}
					onChange={(e) => setGenerateAudio(e.target.checked)}
				/>
				台本に続けて音声も作る
			</label>
			<div className="flex items-center gap-2">
				<Button type="submit" disabled={pending}>
					作って台本を生成
				</Button>
				<Button type="button" variant="ghost" onClick={onCancel}>
					やめる
				</Button>
				{error && <span className="text-sm text-destructive">{error}</span>}
			</div>
		</form>
	);
}
