import { Button } from "@/components/ui/button";
import { Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { useState } from "react";

/** 本文の大きさの上限 (worker の `MAX_FILE_BYTES` と同じ) */
const MAX_BODY_BYTES = 64 * 1024;
const NAME_PATTERN = /^[a-z0-9](?:[a-z0-9-]{0,62}[a-z0-9])?$/;

export interface SkillInput {
	name: string;
	description: string;
	body: string;
}

interface SkillFormProps {
	initial?: SkillInput;
	submitLabel: string;
	pending?: boolean;
	error?: string | null;
	onSubmit: (input: SkillInput) => void;
}

/** skill の作成・編集 (CMS の `skills`。名前と説明は SKILL.md の frontmatter と同じ決まり) */
export function SkillForm({
	initial,
	submitLabel,
	pending,
	error,
	onSubmit,
}: SkillFormProps) {
	const [name, setName] = useState(initial?.name ?? "");
	const [description, setDescription] = useState(initial?.description ?? "");
	const [body, setBody] = useState(initial?.body ?? "");

	const problem = !NAME_PATTERN.test(name.trim())
		? "名前は英小文字・数字・ハイフン (64 文字まで。ハイフンで始めない・終わらない)"
		: description.trim() === ""
			? "説明を書いてください"
			: new TextEncoder().encode(body).length > MAX_BODY_BYTES
				? "本文は 64KB までです"
				: null;

	return (
		<form
			className="grid max-w-xl gap-6"
			onSubmit={(e) => {
				e.preventDefault();
				if (problem) return;
				onSubmit({
					name: name.trim(),
					// 説明はシステムプロンプトに 1 行で入るので改行を除く
					description: description.replace(/\s+/g, " ").trim(),
					body,
				});
			}}
		>
			<Field
				label="名前"
				htmlFor="skill-name"
				hint="英小文字・数字・ハイフン。同じ名前の skill は、番組の一覧で下にある方が優先します"
			>
				<Input
					id="skill-name"
					className="font-mono"
					value={name}
					onChange={(e) => setName(e.target.value)}
					placeholder="my-show-tone"
				/>
			</Field>
			<Field
				label="説明"
				htmlFor="skill-description"
				hint="いつ読むかが分かる 1 行。LLM はこの説明を見て本文を読むかを決めます"
			>
				<Input
					id="skill-description"
					value={description}
					onChange={(e) => setDescription(e.target.value)}
					maxLength={1024}
					placeholder="この番組の口調とコーナーの決まり。台本を書き始める前に読む"
				/>
			</Field>
			<Field label="本文" htmlFor="skill-body" hint="Markdown。64KB まで">
				<Textarea
					id="skill-body"
					className="min-h-64 font-mono text-xs"
					value={body}
					onChange={(e) => setBody(e.target.value)}
				/>
			</Field>
			<div className="flex items-center gap-3 border-t border-border pt-6">
				<Button type="submit" disabled={!!problem || pending}>
					{submitLabel}
				</Button>
				{(problem || error) && (
					<span className="text-sm text-destructive">{problem ?? error}</span>
				)}
			</div>
		</form>
	);
}
