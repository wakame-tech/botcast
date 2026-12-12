import { JsonSchemaForm } from "@/components/JsonSchemaForm";
import {
	SkillsField,
	skillRows,
	skillsFromRows,
} from "@/components/podcast/SkillsField";
import { Button } from "@/components/ui/button";
import { Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { NativeSelect } from "@/components/ui/native-select";
import { Textarea } from "@/components/ui/textarea";
import { CmsPlayButton } from "@/components/voice/VoiceAudio";
import { VoiceIcon } from "@/components/voice/VoiceIcon";
import { useSession } from "@/hooks/useSession";
import { useVoices } from "@/hooks/useVoices";
import {
	$cms,
	CMS_TENANT,
	type Cast,
	type PodcastSchedule,
	type PodcastSkills,
	type ScheduleGenerator,
	recordToFetchAllowedHost,
	recordToScript,
} from "@/lib/cms_client";
import { Link } from "@tanstack/react-router";
import { useState } from "react";

/** 事前に取得する資料の URL の数の上限 (worker の `MAX_SOURCES` と同じ) */
const MAX_SOURCES = 10;
/** LLM への指示の長さの上限 (worker の `SCHEDULE_PROMPT_MAX_LENGTH` と同じ) */
const PROMPT_MAX_LENGTH = 8000;
const DEFAULT_CRON = "0 0 12 * * Fri *";

/** テキストエリアの URL (1 行に 1 つ) を配列にする */
const parseSources = (text: string): string[] =>
	text
		.split("\n")
		.map((s) => s.trim())
		.filter((s) => s.length > 0);

/** URL のホストが取得を許可されたホストか (worker も同じ確認をする。ここでは入力の目安) */
const sourceProblem = (url: string, hosts: string[]): string | null => {
	let parsed: URL;
	try {
		parsed = new URL(url);
	} catch {
		return "URL の形式ではありません";
	}
	if (parsed.protocol !== "https:") return "https の URL だけ使えます";
	if (!hosts.includes(parsed.hostname.toLowerCase()))
		return `${parsed.hostname} は取得を許可されたホストではありません`;
	return null;
};

export interface PodcastEditorValues {
	icon: string;
	title: string;
	description: string;
	cast: Cast;
	/** 保存しない (消す) ときは undefined */
	schedule: PodcastSchedule | undefined;
	/** 組み込みの skill を使う (差し替えない) ときは undefined */
	skills: PodcastSkills | undefined;
}

/** 新しい番組の data。自動生成・skill の差し替えを保存しないときはキーごと外す */
export const toPodcastData = ({
	schedule,
	skills,
	...rest
}: PodcastEditorValues) => ({
	...rest,
	...(schedule ? { schedule } : {}),
	...(skills ? { skills } : {}),
});

interface CastRow {
	key: number;
	alias: string;
	slug: string;
}

let nextRowKey = 0;

interface PodcastEditorProps {
	initial?: Partial<PodcastEditorValues>;
	submitLabel: string;
	pending?: boolean;
	error?: string | null;
	onSubmit: (values: PodcastEditorValues) => void;
}

/** 番組の作成・編集: 1 行に 1 項目。基本・配役・自動生成を 1 つのフォームで保存する */
export function PodcastEditor({
	initial,
	submitLabel,
	pending,
	error,
	onSubmit,
}: PodcastEditorProps) {
	const { userId } = useSession();
	const schedule = initial?.schedule;

	const [icon, setIcon] = useState(initial?.icon ?? "🎧");
	const [title, setTitle] = useState(initial?.title ?? "");
	const [description, setDescription] = useState(initial?.description ?? "");
	const [rows, setRows] = useState<CastRow[]>(() =>
		Object.entries(initial?.cast ?? {}).map(([alias, slug]) => ({
			key: nextRowKey++,
			alias,
			slug,
		})),
	);
	const [enabled, setEnabled] = useState(schedule?.enabled ?? false);
	const [cron, setCron] = useState(schedule?.cron ?? DEFAULT_CRON);
	const [generator, setGenerator] = useState<ScheduleGenerator>(
		schedule?.generator ?? "script",
	);
	const [scriptId, setScriptId] = useState(schedule?.script_id ?? "");
	const [args, setArgs] = useState<Record<string, unknown>>(
		schedule?.arguments ?? {},
	);
	const [prompt, setPrompt] = useState(schedule?.prompt ?? "");
	const [sourcesText, setSourcesText] = useState(
		(schedule?.sources ?? []).join("\n"),
	);
	const [skillRowsState, setSkillRows] = useState(() =>
		skillRows(initial?.skills),
	);
	const skillsResult = skillsFromRows(skillRowsState);

	const { list: voices, voices: voiceMap } = useVoices();
	const { data: scriptRecords } = $cms.useQuery(
		"get",
		"/t/{tenantId}/records/{collectionId}",
		{ params: { path: { tenantId: CMS_TENANT, collectionId: "scripts" } } },
	);
	const { data: hostRecords } = $cms.useQuery(
		"get",
		"/t/{tenantId}/records/{collectionId}",
		{
			params: {
				path: { tenantId: CMS_TENANT, collectionId: "fetch_allowed_hosts" },
			},
		},
	);
	const scripts = (scriptRecords ?? [])
		.map(recordToScript)
		.filter((s) => s.owner_id === userId || s.id === scriptId);
	const argsSchema = scripts.find((s) => s.id === scriptId)?.arguments ?? {};
	const allowedHosts = (hostRecords ?? [])
		.map(recordToFetchAllowedHost)
		.filter((h) => h.enabled)
		.map((h) => h.host);

	// 配役の確かめ
	const aliases = rows.map((r) => r.alias.trim()).filter((a) => a !== "");
	const castError =
		aliases.length !== new Set(aliases).size
			? "別名が重複しています"
			: rows.some((r) => r.alias.trim() === "" && r.slug !== "")
				? "別名が空の配役があります"
				: aliases.some((a) => /^[0-9]+$/.test(a))
					? "数字だけの別名は使えません (旧形式の speaker と区別するため)"
					: null;
	const updateRow = (key: number, patch: Partial<CastRow>) =>
		setRows(rows.map((r) => (r.key === key ? { ...r, ...patch } : r)));

	// 自動生成の確かめ
	const sources = parseSources(sourcesText);
	const sourceProblems = sources
		.map((url) => ({ url, problem: sourceProblem(url, allowedHosts) }))
		.filter((p) => p.problem !== null);
	// LLM は指示が無くても番組の題名・説明と skill で書ける
	const complete = generator === "script" ? scriptId !== "" : true;
	const scheduleError =
		sources.length > MAX_SOURCES
			? `URL は ${MAX_SOURCES} 個までです`
			: (enabled || schedule) && !complete
				? "自動生成の設定には、スクリプトを選んでください"
				: null;

	const invalid =
		title.trim() === "" ||
		!!castError ||
		!!scheduleError ||
		!!skillsResult.error;

	const buildSchedule = (): PodcastSchedule | undefined => {
		// スキーマは script なら script_id を求める。足りなければ保存しない
		if (!complete) return undefined;
		const next: PodcastSchedule = { cron: cron.trim(), generator, enabled };
		if (scriptId) next.script_id = scriptId;
		if (generator === "script") next.arguments = args;
		else if (prompt.trim()) next.prompt = prompt;
		if (sources.length > 0) next.sources = sources;
		return next;
	};

	return (
		<form
			className="grid max-w-xl gap-7"
			onSubmit={(e) => {
				e.preventDefault();
				if (invalid) return;
				onSubmit({
					icon: icon.trim() || "🎧",
					title: title.trim(),
					description: description.trim(),
					cast: Object.fromEntries(
						rows
							.filter((r) => r.alias.trim() !== "" && r.slug !== "")
							.map((r) => [r.alias.trim(), r.slug]),
					),
					schedule: buildSchedule(),
					skills: skillsResult.value,
				});
			}}
		>
			<Field label="アイコン" htmlFor="podcast-icon" hint="絵文字 1 文字">
				<Input
					id="podcast-icon"
					className="w-20 text-center text-xl"
					value={icon}
					onChange={(e) => setIcon(e.target.value)}
				/>
			</Field>
			<Field label="タイトル" htmlFor="podcast-title">
				<Input
					id="podcast-title"
					value={title}
					onChange={(e) => setTitle(e.target.value)}
					required
				/>
			</Field>
			<Field label="説明" htmlFor="podcast-description">
				<Textarea
					id="podcast-description"
					value={description}
					onChange={(e) => setDescription(e.target.value)}
				/>
			</Field>

			<div className="grid gap-2">
				<span className="text-sm font-medium">配役</span>
				<span className="text-xs text-muted-foreground">
					台本の speaker には別名を書きます。声は
					<Link
						to="/users/$userId"
						params={{ userId: userId ?? "" }}
						search={{ tab: "voices" }}
						className="text-brand-ink"
					>
						マイページの「声」
					</Link>
					で作れます。
				</span>
				{rows.length > 0 && (
					<ul className="m-0 grid list-none gap-2 p-0">
						{rows.map((row) => {
							const voice = voiceMap.get(row.slug);
							return (
								<li key={row.key} className="flex items-center gap-2">
									<VoiceIcon
										file={voice?.icon}
										name={row.alias || voice?.name || "?"}
										className="h-9 w-9 shrink-0"
									/>
									<Input
										className="w-32 shrink-0"
										aria-label="別名"
										placeholder="別名"
										value={row.alias}
										onChange={(e) =>
											updateRow(row.key, { alias: e.target.value })
										}
									/>
									<NativeSelect
										className="min-w-0 flex-1"
										aria-label="声"
										value={row.slug}
										onChange={(e) =>
											updateRow(row.key, { slug: e.target.value })
										}
									>
										<option value="">声を選ぶ</option>
										{voices.map((v) => (
											<option key={v.slug} value={v.slug}>
												{v.name}
											</option>
										))}
										{row.slug !== "" && !voice && (
											<option value={row.slug}>
												{row.slug} (見つかりません)
											</option>
										)}
									</NativeSelect>
									{voice?.sample && <CmsPlayButton file={voice.sample} />}
									<Button
										type="button"
										variant="ghost"
										size="sm"
										onClick={() =>
											setRows(rows.filter((r) => r.key !== row.key))
										}
									>
										削除
									</Button>
								</li>
							);
						})}
					</ul>
				)}
				<div>
					<Button
						type="button"
						variant="outline"
						size="sm"
						onClick={() =>
							setRows([...rows, { key: nextRowKey++, alias: "", slug: "" }])
						}
					>
						配役を追加
					</Button>
				</div>
				{castError && (
					<span className="text-xs text-destructive">{castError}</span>
				)}
			</div>

			<section className="grid gap-4 border-t border-border pt-6">
				<div className="grid gap-1">
					<h2 className="m-0 text-base font-semibold">LLM の設定</h2>
					<p className="m-0 text-xs text-muted-foreground">
						LLM で台本を作るとき (手動の「台本を生成」と、自動生成の LLM)
						に使います
					</p>
				</div>
				<SkillsField
					rows={skillRowsState}
					onChange={setSkillRows}
					error={skillsResult.error}
				/>
			</section>

			<h2 className="m-0 border-t border-border pt-6 text-base font-semibold">
				自動生成
			</h2>
			<label className="flex items-center gap-2 text-sm font-medium">
				<input
					type="checkbox"
					className="h-4 w-4 accent-[#14b8a6]"
					checked={enabled}
					onChange={(e) => setEnabled(e.target.checked)}
				/>
				自動で生成する
			</label>
			<Field
				label="いつ"
				htmlFor="schedule-cron"
				hint="cron (秒 分 時 日 月 曜日 年、UTC)。毎週月曜 7:00 (日本時間) は 0 0 22 * * Sun *"
			>
				<Input
					id="schedule-cron"
					className="font-mono"
					value={cron}
					onChange={(e) => setCron(e.target.value)}
				/>
			</Field>
			<div className="grid gap-1.5">
				<span className="text-sm font-medium" id="schedule-generator">
					作り方
				</span>
				<div
					aria-labelledby="schedule-generator"
					className="inline-flex w-fit rounded-md border border-input p-0.5"
				>
					{(
						[
							["script", "スクリプト"],
							["llm", "LLM"],
						] as const
					).map(([value, label]) => (
						<button
							key={value}
							type="button"
							aria-pressed={generator === value}
							className={`rounded px-4 py-1.5 text-sm ${
								generator === value
									? "bg-primary text-primary-foreground"
									: "text-foreground/80 hover:bg-muted"
							}`}
							onClick={() => setGenerator(value as ScheduleGenerator)}
						>
							{label}
						</button>
					))}
				</div>
				{generator === "llm" && (
					<span className="text-xs text-muted-foreground">
						マイページの API キーとモデル、上の「LLM の設定」を使います
					</span>
				)}
			</div>
			{generator === "script" ? (
				<>
					<Field label="スクリプト" htmlFor="schedule-script">
						<NativeSelect
							id="schedule-script"
							value={scriptId}
							onChange={(e) => {
								// スクリプトが変わると引数のスキーマも変わるので値を捨てる
								setScriptId(e.target.value);
								setArgs({});
							}}
						>
							<option value="">選ぶ</option>
							{scripts.map((s) => (
								<option key={s.id} value={s.id}>
									{s.title}
								</option>
							))}
						</NativeSelect>
					</Field>
					{Object.keys(argsSchema).length !== 0 && (
						<div className="grid gap-1.5">
							<span className="text-sm font-medium">引数</span>
							<JsonSchemaForm
								key={scriptId}
								schema={argsSchema}
								formData={args}
								onChange={setArgs}
								hideSubmit
							/>
						</div>
					)}
				</>
			) : (
				<Field
					label="LLM への指示 (任意)"
					htmlFor="schedule-prompt"
					hint="番組の題名・説明・配役は自動で渡します。毎回の決まり (口調・コーナーなど) は skill に書くと、手での作り直しにも効きます。資料の URL は fetch_url ツールで開けます"
				>
					<Textarea
						id="schedule-prompt"
						className="min-h-40"
						value={prompt}
						onChange={(e) => setPrompt(e.target.value)}
						maxLength={PROMPT_MAX_LENGTH}
					/>
				</Field>
			)}
			<Field
				label="資料の URL"
				htmlFor="schedule-sources"
				hint={`1 行に 1 つ、${MAX_SOURCES} 個まで。取得できるホスト: ${
					allowedHosts.length === 0 ? "なし" : allowedHosts.join(", ")
				}`}
				error={
					sourceProblems.length > 0
						? sourceProblems.map((p) => (
								<span key={p.url} className="block">
									{p.url}: {p.problem}
								</span>
							))
						: undefined
				}
			>
				<Textarea
					id="schedule-sources"
					className="font-mono text-xs"
					value={sourcesText}
					onChange={(e) => setSourcesText(e.target.value)}
					placeholder="https://zenn.dev/api/articles?order=weekly&count=5"
				/>
			</Field>
			{scheduleError && (
				<p className="m-0 text-sm text-destructive">{scheduleError}</p>
			)}

			<div className="flex items-center gap-3 border-t border-border pt-6">
				<Button type="submit" disabled={invalid || pending}>
					{submitLabel}
				</Button>
				{error && <span className="text-sm text-destructive">{error}</span>}
			</div>
		</form>
	);
}
