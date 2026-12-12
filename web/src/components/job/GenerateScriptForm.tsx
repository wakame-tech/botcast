import { Button } from "@/components/ui/button";
import { Textarea } from "@/components/ui/textarea";
import { useEnqueueJob } from "@/lib/job_client";
import { useState } from "react";

interface GenerateScriptFormProps {
	episodeId: string;
	onDone: (message: string) => void;
	onCancel: () => void;
}

/** 指示を書いて台本を作り直すジョブを投入する */
export function GenerateScriptForm({
	episodeId,
	onDone,
	onCancel,
}: GenerateScriptFormProps) {
	const [prompt, setPrompt] = useState("");
	const enqueue = useEnqueueJob();

	const handleSubmit = (e: React.FormEvent) => {
		e.preventDefault();
		enqueue.mutate(
			{ type: "generateScript", episodeId, prompt },
			{ onSuccess: () => onDone("台本の生成を始めました") },
		);
	};

	return (
		<form onSubmit={handleSubmit} className="grid gap-3">
			<Textarea
				aria-label="台本の指示"
				placeholder="今回の指示 (任意。空なら番組の題名・説明と skill に沿って書きます)"
				value={prompt}
				onChange={(e) => setPrompt(e.target.value)}
			/>
			<div className="flex items-center gap-2">
				<Button type="submit" size="sm" disabled={enqueue.isPending}>
					台本を作り直す
				</Button>
				<Button type="button" size="sm" variant="ghost" onClick={onCancel}>
					やめる
				</Button>
				{enqueue.isError && (
					<span className="text-sm text-destructive">
						{enqueue.error.message}
					</span>
				)}
			</div>
		</form>
	);
}
