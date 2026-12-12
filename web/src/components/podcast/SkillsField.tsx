import { Button } from "@/components/ui/button";
import { Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { NativeSelect } from "@/components/ui/native-select";
import { Textarea } from "@/components/ui/textarea";
import type { PodcastSkills } from "@/lib/cms_client";

/** skill の件数・1 つの SKILL.md の大きさの上限 (worker の `MAX_SKILLS` / `MAX_FILE_BYTES` と同じ) */
const MAX_SKILLS = 32;
const MAX_SKILL_BYTES = 64 * 1024;

const REPO_PATTERN = /^[A-Za-z0-9][A-Za-z0-9-]*\/[A-Za-z0-9_][A-Za-z0-9._-]*$/;
const REF_OR_PATH_PATTERN = /^[A-Za-z0-9_][A-Za-z0-9._/-]{0,199}$/;
const NAME_PATTERN = /^[a-z0-9-]{1,64}$/;

const SKILL_TEMPLATE = `---
name: my-skill
description: いつ読むかが分かる 1 行の説明
---

# 手引き

`;

export type SkillsMode = "builtin" | "github" | "inline";

/** 編集中の値 (入力欄の文字列のまま持つ) */
export interface SkillsDraft {
	mode: SkillsMode;
	repo: string;
	ref: string;
	path: string;
	/** 使う skill の名前 (カンマ区切り。空なら全部) */
	include: string;
	items: string[];
}

export const skillsDraft = (skills?: PodcastSkills): SkillsDraft => ({
	mode: skills?.source ?? "builtin",
	repo: skills?.source === "github" ? skills.repo : "",
	ref: skills?.source === "github" ? (skills.ref ?? "") : "",
	path: skills?.source === "github" ? (skills.path ?? "") : "",
	include: skills?.source === "github" ? (skills.include ?? []).join(", ") : "",
	items: skills?.source === "inline" ? skills.items : [SKILL_TEMPLATE],
});

const splitNames = (text: string) =>
	text
		.split(",")
		.map((s) => s.trim())
		.filter((s) => s !== "");

const isValidRefOrPath = (s: string) =>
	REF_OR_PATH_PATTERN.test(s) &&
	s.split("/").every((p) => p !== "" && p !== "." && p !== "..");

/** 保存する値と、保存できない理由 (worker も同じ確かめをする。ここでは入力の目安) */
export const skillsFromDraft = (
	d: SkillsDraft,
): { value?: PodcastSkills; error?: string } => {
	if (d.mode === "builtin") return {};
	if (d.mode === "github") {
		const repo = d.repo.trim();
		const ref = d.ref.trim();
		const path = d.path.trim().replace(/\/+$/, "");
		const include = splitNames(d.include);
		if (!REPO_PATTERN.test(repo))
			return { error: "repo は owner/name の形で書いてください" };
		if (ref && (!isValidRefOrPath(ref) || ref.includes("..")))
			return { error: "ref (ブランチ・タグ・commit) の形が正しくありません" };
		if (path && !isValidRefOrPath(path))
			return { error: "path は repo の中の相対パスで書いてください" };
		if (include.some((n) => !NAME_PATTERN.test(n)))
			return { error: "skill の名前は英小文字・数字・ハイフンです" };
		const value: PodcastSkills = { source: "github", repo };
		if (ref) value.ref = ref;
		if (path) value.path = path;
		if (include.length > 0) value.include = include;
		return { value };
	}
	const items = d.items.filter((s) => s.trim() !== "");
	if (items.length === 0) return { error: "skill を 1 つ以上書いてください" };
	if (items.length > MAX_SKILLS)
		return { error: `skill は ${MAX_SKILLS} 個までです` };
	for (const [i, item] of items.entries()) {
		if (!item.startsWith("---"))
			return {
				error: `${i + 1} 個目: 先頭に --- で囲んだ name と description が要ります`,
			};
		if (new TextEncoder().encode(item).length > MAX_SKILL_BYTES)
			return { error: `${i + 1} 個目: 64KB までです` };
	}
	return { value: { source: "inline", items } };
};

interface SkillsFieldProps {
	draft: SkillsDraft;
	onChange: (draft: SkillsDraft) => void;
	error?: string;
}

/** 台本生成の LLM に読ませる skill: 組み込み (既定)・公開 GitHub repo・直接書く */
export function SkillsField({ draft, onChange, error }: SkillsFieldProps) {
	const set = (patch: Partial<SkillsDraft>) => onChange({ ...draft, ...patch });
	return (
		<div className="grid gap-4">
			<Field
				label="LLM の手引き (skill)"
				htmlFor="skills-mode"
				hint="LLM で台本を作るときに、書き方の手引きとして読ませます"
			>
				<NativeSelect
					id="skills-mode"
					value={draft.mode}
					onChange={(e) => set({ mode: e.target.value as SkillsMode })}
				>
					<option value="builtin">組み込み (おすすめ)</option>
					<option value="github">公開 GitHub repo の skill に差し替える</option>
					<option value="inline">自分で書いた skill に差し替える</option>
				</NativeSelect>
			</Field>
			{draft.mode !== "builtin" && (
				<aside className="rounded-md border border-amber-500/40 bg-amber-500/10 p-3 text-xs leading-relaxed">
					差し替えた skill は自己責任で使ってください。LLM は skill
					の指示をそのまま読みます。 中身を確かめていない skill
					を使うと、番組・エピソード・お便りなどの内容を外の Web
					ページに送るよう仕向けられるおそれがあります。組み込みの skill
					は使われなくなり、 読み込めないときは台本の生成が失敗します。
					{draft.mode === "github"
						? " ref にブランチを書くと、repo の持ち主があとから中身を変えられます。中身を確かめた commit の ID で固定するのがおすすめです。"
						: " 直接書いた skill は番組の設定と同じく、誰でも読めます。秘密は書かないでください。"}
				</aside>
			)}
			{draft.mode === "github" && (
				<>
					<Field
						label="repo"
						htmlFor="skills-repo"
						hint="owner/name (公開 repo のみ)"
					>
						<Input
							id="skills-repo"
							className="font-mono"
							value={draft.repo}
							onChange={(e) => set({ repo: e.target.value })}
							placeholder="anthropics/skills"
						/>
					</Field>
					<Field
						label="ref"
						htmlFor="skills-ref"
						hint="commit の ID・タグ・ブランチ。空なら既定のブランチ"
					>
						<Input
							id="skills-ref"
							className="font-mono"
							value={draft.ref}
							onChange={(e) => set({ ref: e.target.value })}
						/>
					</Field>
					<Field
						label="path"
						htmlFor="skills-path"
						hint="skill のディレクトリ (<name>/SKILL.md) が並ぶ場所。空なら repo の直下"
					>
						<Input
							id="skills-path"
							className="font-mono"
							value={draft.path}
							onChange={(e) => set({ path: e.target.value })}
							placeholder="skills"
						/>
					</Field>
					<Field
						label="使う skill"
						htmlFor="skills-include"
						hint="名前をカンマ区切りで。空なら全部"
					>
						<Input
							id="skills-include"
							className="font-mono"
							value={draft.include}
							onChange={(e) => set({ include: e.target.value })}
						/>
					</Field>
				</>
			)}
			{draft.mode === "inline" && (
				<div className="grid gap-3">
					{draft.items.map((item, i) => (
						<div
							// biome-ignore lint/suspicious/noArrayIndexKey: 並べ替えない入力欄の一覧
							key={i}
							className="grid gap-1.5"
						>
							<div className="flex items-center justify-between">
								<span className="text-sm font-medium">SKILL.md ({i + 1})</span>
								<Button
									type="button"
									variant="destructive"
									size="sm"
									onClick={() =>
										set({ items: draft.items.filter((_, j) => j !== i) })
									}
								>
									削除
								</Button>
							</div>
							<Textarea
								aria-label={`SKILL.md (${i + 1})`}
								className="min-h-40 font-mono text-xs"
								value={item}
								onChange={(e) =>
									set({
										items: draft.items.map((s, j) =>
											j === i ? e.target.value : s,
										),
									})
								}
							/>
						</div>
					))}
					<div>
						<Button
							type="button"
							variant="outline"
							size="sm"
							onClick={() => set({ items: [...draft.items, SKILL_TEMPLATE] })}
						>
							skill を追加
						</Button>
					</div>
				</div>
			)}
			{error && <span className="text-xs text-destructive">{error}</span>}
		</div>
	);
}
