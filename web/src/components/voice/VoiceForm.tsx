import { Button } from "@/components/ui/button";
import { Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import type { Voice, VoiceParams } from "@/lib/cms_client";
import type * as React from "react";
import { useState } from "react";

/** フォームで編集する声のフィールド (ファイルのフィールドは別に扱う) */
export type VoiceInput = Pick<
	Voice,
	| "slug"
	| "name"
	| "engine"
	| "voice_id"
	| "styles"
	| "params"
	| "seed"
	| "caption"
>;

/** VoiceInput のキー (更新時に既存の data から消して入れ直す) */
export const VOICE_INPUT_KEYS = [
	"slug",
	"name",
	"engine",
	"voice_id",
	"styles",
	"params",
	"seed",
	"caption",
] as const;

/** CMS のスキーマの `slug` の pattern と同じ (数字だけの speaker は旧形式のスタイル ID) */
export const SLUG_PATTERN = "^[a-z][a-z0-9_\\-]*$";

const PARAM_KEYS = ["speed", "pitch", "intonation", "volume"] as const;

const PARAM_LABELS: Record<(typeof PARAM_KEYS)[number], string> = {
	speed: "話速",
	pitch: "音高",
	intonation: "抑揚",
	volume: "音量",
};

interface Row {
	key: number;
	name: string;
	value: string;
}

let nextRowKey = 0;
const toRows = (record: Record<string, string> | undefined): Row[] =>
	Object.entries(record ?? {}).map(([name, value]) => ({
		key: nextRowKey++,
		name,
		value,
	}));

const optionalNumber = (value: string): number | undefined =>
	value.trim() === "" ? undefined : Number(value);

const optionalString = (value: string): string | undefined =>
	value.trim() === "" ? undefined : value.trim();

/** undefined の値と空のオブジェクトを除いた data を作る */
export const voiceInputToData = (input: VoiceInput): Record<string, unknown> =>
	Object.fromEntries(
		Object.entries(input).filter(
			([, v]) =>
				v !== undefined &&
				!(typeof v === "object" && v !== null && Object.keys(v).length === 0),
		),
	);

interface VoiceFormProps {
	value?: VoiceInput;
	onSubmit: (input: VoiceInput) => void | Promise<void>;
	/** form の id (画面の見出しの保存ボタンから `form` 属性で送る) */
	id?: string;
	/** あればフォームの下に主ボタンを出す (無ければ外のボタンで送る) */
	submitLabel?: string;
	/** caption の下に置く行 (声の画面の音声ファイル) */
	files?: React.ReactNode;
}

/** 声の作成・編集のフォーム (1 行に 1 項目。詳しい調整は折りたたむ) */
export function VoiceForm({
	value,
	onSubmit,
	id = "voice-form",
	submitLabel,
	files,
}: VoiceFormProps) {
	const [slug, setSlug] = useState(value?.slug ?? "");
	const [name, setName] = useState(value?.name ?? "");
	const [engine, setEngine] = useState(value?.engine ?? "voicevox");
	const [voiceId, setVoiceId] = useState(value?.voice_id ?? "");
	const [caption, setCaption] = useState(value?.caption ?? "");
	const [seed, setSeed] = useState(value?.seed?.toString() ?? "");
	const [params, setParams] = useState<Record<string, string>>(
		Object.fromEntries(
			PARAM_KEYS.map((k) => [k, value?.params?.[k]?.toString() ?? ""]),
		),
	);
	const [extra, setExtra] = useState(
		value?.params?.extra ? JSON.stringify(value.params.extra, null, 2) : "",
	);
	const [styles, setStyles] = useState<Row[]>(toRows(value?.styles));
	const [error, setError] = useState<string>();
	const [saving, setSaving] = useState(false);
	const [saved, setSaved] = useState(false);

	const handleSubmit = async () => {
		let extraValue: Record<string, unknown> | undefined;
		if (extra.trim() !== "") {
			try {
				extraValue = JSON.parse(extra);
			} catch {
				setError("extra は JSON のオブジェクトで書いてください");
				return;
			}
		}
		const voiceParams: VoiceParams = {
			...Object.fromEntries(
				PARAM_KEYS.map((k) => [k, optionalNumber(params[k] ?? "")]).filter(
					([, v]) => v !== undefined,
				),
			),
			...(extraValue ? { extra: extraValue } : {}),
		};
		const stylesValue = Object.fromEntries(
			styles
				.filter((r) => r.name.trim() !== "" && r.value.trim() !== "")
				.map((r) => [r.name.trim(), r.value.trim()]),
		);
		setError(undefined);
		setSaved(false);
		setSaving(true);
		try {
			await onSubmit({
				slug: slug.trim(),
				name: name.trim(),
				engine: engine.trim(),
				voice_id: optionalString(voiceId),
				caption: optionalString(caption),
				seed: optionalNumber(seed),
				params: voiceParams,
				styles: stylesValue,
			});
			setSaved(true);
		} finally {
			setSaving(false);
		}
	};

	const rowInput = (
		row: Row,
		key: "name" | "value",
		placeholder: string,
		label: string,
	) => (
		<Input
			placeholder={placeholder}
			aria-label={label}
			value={row[key]}
			onChange={(e) =>
				setStyles(
					styles.map((r) =>
						r.key === row.key ? { ...r, [key]: e.target.value } : r,
					),
				)
			}
		/>
	);

	return (
		<form
			id={id}
			className="grid gap-6"
			onChange={() => setSaved(false)}
			onSubmit={(e) => {
				e.preventDefault();
				handleSubmit().catch((err) => setError(String(err)));
			}}
		>
			<Field label="名前" htmlFor="voice-name">
				<Input
					id="voice-name"
					value={name}
					onChange={(e) => setName(e.target.value)}
					required
				/>
			</Field>
			<Field
				label="slug"
				htmlFor="voice-slug"
				hint={
					value
						? "台本の speaker と番組の配役で使う ID。作ったあとは変えられない"
						: "台本の speaker と番組の配役で使う ID。英小文字で始め、英小文字、数字、-、_ だけ。作ったあとは変えられない"
				}
			>
				<Input
					id="voice-slug"
					className="font-mono read-only:text-muted-foreground"
					value={slug}
					onChange={(e) => setSlug(e.target.value)}
					pattern={SLUG_PATTERN}
					// 配役・台本は slug で声を参照するので、作成後は変えない
					readOnly={value !== undefined}
					required
				/>
			</Field>
			<Field
				label="エンジン"
				htmlFor="voice-engine"
				hint="worker の TTS_ENGINES の名前。例: voicevox、irodori"
			>
				<Input
					id="voice-engine"
					value={engine}
					onChange={(e) => setEngine(e.target.value)}
					required
				/>
			</Field>
			<Field
				label="voice_id"
				htmlFor="voice-voice-id"
				hint={
					<>
						VOICEVOX はスタイル ID、OpenAI 互換は voice
						の名前。参照音声があれば参照音声が優先するので、空か{" "}
						<code>none</code> でよい。参照音声が無いなら必須で、irodori
						で参照音声を使わないなら <code>none</code>
					</>
				}
			>
				<Input
					id="voice-voice-id"
					className="font-mono"
					value={voiceId}
					onChange={(e) => setVoiceId(e.target.value)}
				/>
			</Field>
			<Field
				label="caption"
				htmlFor="voice-caption"
				hint="声の説明。OpenAI 互換で参照音声が無いとき、style の無いセリフに使う。参照音声があると送らない。caption だけの声は行ごとに揺れやすいので、試聴のテイクを参照音声にすると安定する"
			>
				<Textarea
					id="voice-caption"
					className="min-h-16"
					value={caption}
					onChange={(e) => setCaption(e.target.value)}
				/>
			</Field>

			{files}

			<details className="group border-t border-border pt-4">
				<summary className="cursor-pointer text-sm text-muted-foreground hover:text-foreground">
					詳しい調整 (seed、話速、音高、抑揚、音量、extra、styles)
				</summary>
				<div className="mt-6 grid gap-6">
					<Field
						label="seed"
						htmlFor="voice-seed"
						hint="同じ台本で同じ声にする。空ならエンジン任せ。試聴のテイクを参照音声にすると、そのテイクの seed になる"
					>
						<Input
							id="voice-seed"
							className="tabular-nums"
							type="number"
							step={1}
							value={seed}
							onChange={(e) => setSeed(e.target.value)}
						/>
					</Field>
					{PARAM_KEYS.map((k) => (
						<Field
							key={k}
							label={`${PARAM_LABELS[k]} (${k})`}
							htmlFor={`voice-param-${k}`}
						>
							<Input
								id={`voice-param-${k}`}
								className="tabular-nums"
								type="number"
								step="any"
								placeholder="空ならエンジンの既定"
								value={params[k]}
								onChange={(e) => setParams({ ...params, [k]: e.target.value })}
							/>
						</Field>
					))}
					<Field
						label="extra"
						htmlFor="voice-extra"
						hint="エンジンにそのまま渡す値。JSON のオブジェクト"
					>
						<Textarea
							id="voice-extra"
							className="font-mono"
							value={extra}
							onChange={(e) => setExtra(e.target.value)}
						/>
					</Field>
					<div className="grid gap-1.5">
						<span className="text-sm font-medium">styles</span>
						<span className="text-xs text-muted-foreground">
							VOICEVOX 互換。台本の style の名前からスタイル ID への対応。無い
							style は既定のスタイルで読む
						</span>
						{styles.length > 0 && (
							<ul className="mt-1 grid gap-2">
								{styles.map((row) => (
									<li key={row.key} className="flex items-center gap-2">
										{rowInput(
											row,
											"name",
											"style の名前 (例: ささやき)",
											"style の名前",
										)}
										{rowInput(row, "value", "スタイル ID", "スタイル ID")}
										<Button
											type="button"
											variant="destructive"
											size="sm"
											onClick={() =>
												setStyles(styles.filter((r) => r.key !== row.key))
											}
										>
											削除
										</Button>
									</li>
								))}
							</ul>
						)}
						<div>
							<Button
								type="button"
								variant="ghost"
								size="sm"
								className="-ml-3"
								onClick={() =>
									setStyles([
										...styles,
										{ key: nextRowKey++, name: "", value: "" },
									])
								}
							>
								style を追加
							</Button>
						</div>
					</div>
				</div>
			</details>

			{(error || saving || saved) && (
				<p
					className={
						error ? "text-sm text-destructive" : "text-sm text-muted-foreground"
					}
					aria-live="polite"
				>
					{error ?? (saving ? "保存中" : "保存しました")}
				</p>
			)}
			{submitLabel && (
				<div className="border-t border-border pt-6">
					<Button type="submit" disabled={saving}>
						{submitLabel}
					</Button>
				</div>
			)}
		</form>
	);
}
