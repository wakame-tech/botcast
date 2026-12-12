import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { NativeSelect } from "@/components/ui/native-select";
import { useSkills } from "@/hooks/useSkills";
import {
	BUILTIN_SKILL_NAMES,
	type PodcastSkills,
	type SkillSource,
} from "@/lib/cms_client";

/** 読み込み元の数の上限 (worker の `MAX_SKILL_SOURCES` と同じ) */
const MAX_SOURCES = 8;

const REPO_PATTERN = /^[A-Za-z0-9][A-Za-z0-9-]*\/[A-Za-z0-9_][A-Za-z0-9._-]*$/;
const REF_OR_PATH_PATTERN = /^[A-Za-z0-9_][A-Za-z0-9._/-]{0,199}$/;
const NAME_PATTERN = /^[a-z0-9-]{1,64}$/;

/** 編集中の 1 行 (入力欄の文字列のまま持つ) */
export type SkillRow =
	| { key: number; source: "builtin" }
	| {
			key: number;
			source: "github";
			repo: string;
			ref: string;
			path: string;
			/** 使う skill の名前 (カンマ区切り。空なら全部) */
			include: string;
			always: boolean;
			private: boolean;
	  }
	| { key: number; source: "cms"; skillId: string; always: boolean };

let nextKey = 0;

const builtinRow = (): SkillRow => ({ key: nextKey++, source: "builtin" });
const githubRow = (): SkillRow => ({
	key: nextKey++,
	source: "github",
	repo: "",
	ref: "",
	path: "",
	include: "",
	always: false,
	private: false,
});

const cmsRow = (): SkillRow => ({
	key: nextKey++,
	source: "cms",
	skillId: "",
	always: false,
});

/** 保存した値から行を作る。値が無ければ組み込みの 1 行 */
export const skillRows = (skills?: PodcastSkills): SkillRow[] =>
	(skills ?? [{ source: "builtin" }]).map((s) =>
		s.source === "builtin"
			? builtinRow()
			: s.source === "cms"
				? {
						key: nextKey++,
						source: "cms",
						skillId: s.skill_id,
						always: s.always ?? false,
					}
				: {
						key: nextKey++,
						source: "github",
						repo: s.repo,
						ref: s.ref ?? "",
						path: s.path ?? "",
						include: (s.include ?? []).join(", "),
						always: s.always ?? false,
						private: s.private ?? false,
					},
	);

const splitNames = (text: string) =>
	text
		.split(",")
		.map((s) => s.trim())
		.filter((s) => s !== "");

const isValidRefOrPath = (s: string) =>
	REF_OR_PATH_PATTERN.test(s) &&
	s.split("/").every((p) => p !== "" && p !== "." && p !== "..");

/**
 * 保存する値と、保存できない理由 (worker も同じ確かめをする。ここでは入力の目安)。
 * 組み込みの 1 行だけなら値を持たない (既定と同じ)
 */
export const skillsFromRows = (
	rows: SkillRow[],
): { value?: PodcastSkills; error?: string } => {
	if (rows.length > MAX_SOURCES)
		return { error: `読み込み元は ${MAX_SOURCES} 個までです` };
	const value: SkillSource[] = [];
	for (const [i, row] of rows.entries()) {
		if (row.source === "builtin") {
			value.push({ source: "builtin" });
			continue;
		}
		const at = `${i + 1} 行目`;
		if (row.source === "cms") {
			if (!row.skillId) return { error: `${at}: skill を選んでください` };
			const source: SkillSource = { source: "cms", skill_id: row.skillId };
			if (row.always) source.always = true;
			value.push(source);
			continue;
		}
		const repo = row.repo.trim();
		const ref = row.ref.trim();
		const path = row.path.trim().replace(/\/+$/, "");
		const include = splitNames(row.include);
		if (!REPO_PATTERN.test(repo))
			return { error: `${at}: repo は owner/name の形で書いてください` };
		if (ref && (!isValidRefOrPath(ref) || ref.includes("..")))
			return {
				error: `${at}: ref (commit・タグ・ブランチ) の形が正しくありません`,
			};
		if (path && !isValidRefOrPath(path))
			return { error: `${at}: path は repo の中の相対パスで書いてください` };
		if (include.some((n) => !NAME_PATTERN.test(n)))
			return { error: `${at}: skill の名前は英小文字・数字・ハイフンです` };
		const source: SkillSource = { source: "github", repo };
		if (ref) source.ref = ref;
		if (path) source.path = path;
		if (include.length > 0) source.include = include;
		if (row.always) source.always = true;
		if (row.private) source.private = true;
		value.push(source);
	}
	if (value.length === 1 && value[0]?.source === "builtin") return {};
	return { value };
};

interface SkillsFieldProps {
	rows: SkillRow[];
	onChange: (rows: SkillRow[]) => void;
	error?: string;
}

/** 台本生成の LLM に読ませる skill の読み込み元の一覧 (上から重ね、同じ名前は下が優先) */
export function SkillsField({ rows, onChange, error }: SkillsFieldProps) {
	const update = (key: number, patch: Partial<SkillRow>) =>
		onChange(
			rows.map((r) => (r.key === key ? ({ ...r, ...patch } as SkillRow) : r)),
		);
	const move = (i: number, by: number) => {
		const a = rows[i];
		const b = rows[i + by];
		if (!a || !b) return;
		const next = [...rows];
		next[i] = b;
		next[i + by] = a;
		onChange(next);
	};
	const hasExternal = rows.some((r) => r.source === "github");
	const { list: mySkills } = useSkills();
	const hasBuiltin = rows.some((r) => r.source === "builtin");

	return (
		<div className="grid gap-3">
			<div className="grid gap-1">
				<span className="text-sm font-medium">手引き (skill)</span>
				<span className="text-xs text-muted-foreground">
					台本の書き方の手引きです。上から順に重ね、同じ名前の skill
					は下の行が優先します。行が無ければ skill を使いません。
				</span>
			</div>
			{rows.length === 0 && (
				<p className="m-0 text-sm text-muted-foreground">skill を使いません</p>
			)}
			{rows.map((row, i) => (
				<div
					key={row.key}
					className="grid gap-2 rounded-md border border-border p-3"
				>
					<div className="flex items-center gap-2">
						<span className="flex-1 text-sm font-medium">
							{row.source === "builtin"
								? `組み込み (${BUILTIN_SKILL_NAMES.join(", ")})`
								: row.source === "cms"
									? "自分の skill"
									: row.private
										? "非公開 GitHub repo"
										: "公開 GitHub repo"}
						</span>
						<Button
							type="button"
							variant="ghost"
							size="sm"
							aria-label="上へ"
							disabled={i === 0}
							onClick={() => move(i, -1)}
						>
							↑
						</Button>
						<Button
							type="button"
							variant="ghost"
							size="sm"
							aria-label="下へ"
							disabled={i === rows.length - 1}
							onClick={() => move(i, 1)}
						>
							↓
						</Button>
						<Button
							type="button"
							variant="destructive"
							size="sm"
							onClick={() => onChange(rows.filter((r) => r.key !== row.key))}
						>
							削除
						</Button>
					</div>
					{row.source === "cms" ? (
						<div className="grid gap-2">
							<NativeSelect
								aria-label="自分の skill"
								value={row.skillId}
								onChange={(e) => update(row.key, { skillId: e.target.value })}
							>
								<option value="">選ぶ</option>
								{row.skillId && !mySkills.some((s) => s.id === row.skillId) && (
									<option value={row.skillId}>
										(見つからない skill: {row.skillId})
									</option>
								)}
								{mySkills.map((s) => (
									<option key={s.id} value={s.id}>
										{s.name}: {s.description}
									</option>
								))}
							</NativeSelect>
							<label className="flex items-center gap-2 text-xs">
								<input
									type="checkbox"
									className="h-4 w-4 accent-[#14b8a6]"
									checked={row.always}
									onChange={(e) =>
										update(row.key, { always: e.target.checked })
									}
								/>
								常に読む (本文を最初から LLM に渡す。番組の方針などに。合計 32KB
								まで)
							</label>
						</div>
					) : row.source === "builtin" ? (
						<span className="text-xs text-muted-foreground">
							script-writing (構成・掛け合い・読み上げ向けの書き方) は常に読み、
							using-sources (資料・お便りの扱い方) は必要なときに読みます
						</span>
					) : (
						<div className="grid gap-2">
							<Input
								aria-label="repo"
								className="font-mono"
								value={row.repo}
								onChange={(e) => update(row.key, { repo: e.target.value })}
								placeholder="owner/name"
							/>
							<div className="grid grid-cols-2 gap-2">
								<Input
									aria-label="ref"
									className="font-mono"
									value={row.ref}
									onChange={(e) => update(row.key, { ref: e.target.value })}
									placeholder="ref (commit・タグ。空なら既定のブランチ)"
								/>
								<Input
									aria-label="path"
									className="font-mono"
									value={row.path}
									onChange={(e) => update(row.key, { path: e.target.value })}
									placeholder="path (<name>/SKILL.md の場所)"
								/>
							</div>
							<Input
								aria-label="使う skill"
								className="font-mono"
								value={row.include}
								onChange={(e) => update(row.key, { include: e.target.value })}
								placeholder="使う skill の名前 (カンマ区切り。空なら全部)"
							/>
							<label className="flex items-center gap-2 text-xs">
								<input
									type="checkbox"
									className="h-4 w-4 accent-[#14b8a6]"
									checked={row.always}
									onChange={(e) =>
										update(row.key, { always: e.target.checked })
									}
								/>
								常に読む (本文を最初から LLM に渡す。番組の方針などに。合計 32KB
								まで)
							</label>
							<label className="flex items-center gap-2 text-xs">
								<input
									type="checkbox"
									className="h-4 w-4 accent-[#14b8a6]"
									checked={row.private}
									onChange={(e) =>
										update(row.key, { private: e.target.checked })
									}
								/>
								非公開 repo (マイページの「設定」の GitHub
								のトークンで読む。repo の名前と path
								は番組の設定として他のユーザーにも見えます)
							</label>
						</div>
					)}
				</div>
			))}
			<div className="flex gap-2">
				{!hasBuiltin && (
					<Button
						type="button"
						variant="outline"
						size="sm"
						onClick={() => onChange([builtinRow(), ...rows])}
					>
						＋ 組み込み
					</Button>
				)}
				<Button
					type="button"
					variant="outline"
					size="sm"
					disabled={rows.length >= MAX_SOURCES}
					onClick={() => onChange([...rows, cmsRow()])}
				>
					＋ 自分の skill
				</Button>
				<Button
					type="button"
					variant="outline"
					size="sm"
					disabled={rows.length >= MAX_SOURCES}
					onClick={() => onChange([...rows, githubRow()])}
				>
					＋ GitHub から追加
				</Button>
			</div>
			{hasExternal && (
				<aside className="rounded-md border border-amber-500/40 bg-amber-500/10 p-3 text-xs leading-relaxed">
					GitHub の skill は自己責任で使ってください。LLM は skill
					の指示をそのまま読みます。中身を確かめていない skill
					を使うと、番組・エピソード・お便りなどの内容を外の Web
					ページに送るよう仕向けられるおそれがあります。ref にブランチを書くと
					repo の持ち主があとから中身を変えられるので、中身を確かめた commit の
					ID
					で固定するのがおすすめです。読み込めないときは台本の生成が失敗します。
				</aside>
			)}
			{error && <span className="text-xs text-destructive">{error}</span>}
		</div>
	);
}
