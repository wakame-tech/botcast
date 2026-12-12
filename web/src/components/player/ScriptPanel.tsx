import { VoiceIcon } from "@/components/voice/VoiceIcon";
import { usePlayer } from "@/hooks/usePlayer";
import { useSession } from "@/hooks/useSession";
import { useVoices } from "@/hooks/useVoices";
import type { Section } from "@/lib/api_client";
import {
	$cms,
	CMS_TENANT,
	type Episode,
	type Voice,
	fetchCmsFile,
	isOwner,
	recordToPodcast,
} from "@/lib/cms_client";
import { cn } from "@/lib/utils";
import { useQuery } from "@tanstack/react-query";
import { useEffect, useRef } from "react";
import Parser from "srt-parser-2";
import type { Line } from "srt-parser-2";

/** worker が音声の区間 (Audio) の字幕に入れる文字 */
const AUDIO_SUBTITLE = "♪";

/** 0 秒も出す (formatMmss は 0 を未設定として扱う) */
const formatStart = (seconds: number) =>
	`${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, "0")}`;

const normalize = (text: string) => text.replace(/\s+/g, "");

const matches = (section: Section, text: string): boolean =>
	section.type === "Audio"
		? text === AUDIO_SUBTITLE
		: normalize(section.text).includes(text);

/** 重ねたセリフ (相づちなど) は字幕で前のセリフの文の間に入るので、見つからなければこの数だけ戻って探す */
const LOOKBEHIND = 4;

/**
 * 字幕の各行の話者を台本から引く。
 * worker はセリフを文に分けて字幕にする (1 セリフ → 複数行) ので、字幕の順に台本を先へ進めながら、行の文を含むセクションを探す。
 * レイヤ (BGM) の音声は字幕に出ないので飛ばす
 */
export const speakersOf = (lines: Line[], sections: Section[]) => {
	let cursor = 0;
	const find = (text: string, from: number) =>
		sections.findIndex(
			(section, i) =>
				i >= from &&
				!(section.type === "Audio" && section.layer) &&
				matches(section, text),
		);
	return lines.map((line) => {
		const text = normalize(line.text);
		let found = find(text, cursor);
		if (found === -1) {
			found = find(text, Math.max(0, cursor - LOOKBEHIND));
		}
		if (found === -1) {
			return undefined;
		}
		cursor = Math.max(cursor, found);
		const section = sections[found];
		return section?.type === "Serif" ? section.speaker : undefined;
	});
};

const fetchSrt = async (url: string): Promise<Line[]> => {
	const srt = await (await fetchCmsFile(url)).text();
	return new Parser().fromSrt(srt);
};

/** 台本に出てくる話者 (出てくる順、重複なし) */
const speakersInSections = (sections: Section[]): string[] => [
	...new Set(sections.flatMap((s) => (s.type === "Serif" ? [s.speaker] : []))),
];

interface Row {
	key: string;
	speaker?: string;
	text: string;
	/** 字幕があるときの開始・終了秒 */
	start?: number;
	end?: number;
}

/** プレイヤーの台本: 冒頭に出演者、続けてセリフ。音声があれば字幕の時刻で今の行を追いかける */
export function ScriptPanel({ episode }: { episode: Episode }) {
	const { userId } = useSession();
	const { state, playFrom } = usePlayer();
	const { data: podcastRecord } = $cms.useQuery(
		"get",
		"/t/{tenantId}/records/{collectionId}/{recordId}",
		{
			params: {
				path: {
					tenantId: CMS_TENANT,
					collectionId: "podcasts",
					recordId: episode.podcast_id,
				},
			},
		},
	);
	const podcast = podcastRecord ? recordToPodcast(podcastRecord) : null;
	// voices は持ち主しか読めない。持ち主以外は頭文字の丸にする
	const { voices } = useVoices(!!podcast && isOwner(podcast, userId));
	const voiceOf = (speaker?: string): Voice | undefined => {
		if (!speaker) return undefined;
		const slug = podcast?.cast[speaker] ?? speaker;
		return voices.get(slug);
	};

	const { data: lines, isPending: linesPending } = useQuery({
		queryKey: ["lines", episode.srt_url],
		queryFn: () => fetchSrt(episode.srt_url ?? ""),
		enabled: !!episode.srt_url,
	});

	const lineSpeakers = lines ? speakersOf(lines, episode.sections) : [];
	const rows: Row[] =
		episode.srt_url && lines
			? lines.map((line, i) => ({
					key: line.id,
					speaker: lineSpeakers[i],
					text: line.text,
					start: line.startSeconds,
					end: line.endSeconds,
				}))
			: episode.sections.map((section, i) => ({
					key: String(i),
					speaker: section.type === "Serif" ? section.speaker : undefined,
					text: section.type === "Serif" ? section.text : AUDIO_SUBTITLE,
				}));

	const isCurrent = state.episode?.id === episode.id;
	const activeKey = isCurrent
		? rows.find(
				(r) =>
					r.start !== undefined &&
					r.end !== undefined &&
					r.start <= state.seconds &&
					state.seconds < r.end,
			)?.key
		: undefined;

	// 今の行が見えるように、パネルの中だけをスクロールする
	const activeRef = useRef<HTMLLIElement>(null);
	// biome-ignore lint/correctness/useExhaustiveDependencies: 行が変わったときだけ動かす
	useEffect(() => {
		activeRef.current?.scrollIntoView({ block: "nearest", behavior: "smooth" });
	}, [activeKey]);

	const speakers = speakersInSections(episode.sections);

	if (episode.srt_url && linesPending) {
		return <p className="px-5 py-6 text-sm text-white/60">読み込み中…</p>;
	}
	if (rows.length === 0) {
		return (
			<p className="px-5 py-6 text-sm text-white/70">
				このエピソードには台本がありません。
			</p>
		);
	}

	return (
		<div>
			{speakers.length > 0 && (
				<div className="flex flex-wrap items-center gap-x-4 gap-y-2 px-5 pt-3 text-sm">
					<span className="text-xs text-white/50">出演</span>
					{speakers.map((speaker) => (
						<span key={speaker} className="flex items-center gap-2">
							<VoiceIcon
								file={voiceOf(speaker)?.icon}
								name={speaker}
								className="h-6 w-6 text-xs"
							/>
							{speaker}
						</span>
					))}
				</div>
			)}
			<ol className="m-0 list-none space-y-1 px-3 py-3 text-[15px] leading-6">
				{rows.map((row) => {
					const active = row.key === activeKey;
					const past =
						isCurrent && row.end !== undefined && row.end <= state.seconds;
					const content = (
						<>
							<VoiceIcon
								file={voiceOf(row.speaker)?.icon}
								name={row.speaker ?? "♪"}
								className={cn(
									"mt-0.5 h-6 w-6 text-xs",
									active && "ring-2 ring-brand",
								)}
							/>
							<span className="min-w-0">
								<span
									className={cn(
										"block text-xs",
										active ? "text-brand" : "text-white/50",
									)}
								>
									{row.speaker}
									{row.start !== undefined && (
										<span className="ml-2 tabular-nums">
											{formatStart(row.start)}
										</span>
									)}
								</span>
								<span className="block">{row.text}</span>
							</span>
						</>
					);
					const rowClass = cn(
						"flex w-full gap-3 rounded-xl px-2 py-2 text-left",
						active
							? "bg-white/10 text-white"
							: past
								? "text-white/50"
								: "text-white/85",
					);
					return (
						<li key={row.key} ref={active ? activeRef : undefined}>
							{row.start !== undefined ? (
								<button
									type="button"
									className={cn(
										rowClass,
										"border-0 bg-transparent hover:bg-white/5",
										active && "bg-white/10 hover:bg-white/10",
									)}
									onClick={() => playFrom(episode, row.start ?? 0)}
								>
									{content}
								</button>
							) : (
								<div className={rowClass}>{content}</div>
							)}
						</li>
					);
				})}
			</ol>
		</div>
	);
}
