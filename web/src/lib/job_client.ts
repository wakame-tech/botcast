import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
	CMS_TENANT,
	type CmsFile,
	type CmsRecord,
	cmsFetch,
	fetchCmsFile,
	toRecordData,
} from "./cms_client";

/**
 * ジョブの引数（worker の `Args` / `PreviewArgs` と同じ形式）。
 * ジョブは CMS の `jobs` に自分のレコードとして作り、worker が CMS から取って実行する
 */
export type JobArgs =
	| { type: "generateAudio"; episodeId: string }
	| {
			type: "generateScript";
			episodeId: string;
			prompt: string;
			/** 台本の生成に続けて同じジョブで音声も生成する */
			generateAudio?: boolean;
	  }
	| { type: "generateEpisode"; podcastId: string }
	| { type: "previewVoice"; voiceId: string; text?: string; count?: number }
	| {
			type: "lintWorld";
			worldId: string;
			changes?: (
				| { op: "put"; path: string; body: string }
				| { op: "delete"; path: string }
			)[];
	  };

/** LLM のトークン数の合計（worker の `Usage`） */
export interface TokenUsage {
	inputTokens: number;
	outputTokens: number;
	cacheCreationInputTokens?: number | null;
	cacheReadInputTokens?: number | null;
}

/** ジョブの状態（CMS の `jobs` の `status`） */
export type JobStatus = "queued" | "running" | "succeeded" | "failed";

export interface JobInfo {
	id: string;
	/** ジョブの種類（`generateAudio` など） */
	name: string;
	status: JobStatus;
	/** 失敗したときのメッセージ */
	error?: string;
	createdAt?: string;
	finishedAt?: string;
	traceId?: string;
	/** LLM を呼んだジョブのトークン数の合計 */
	usage?: TokenUsage;
	/** ジョブの結果（試聴ならテイクの一覧） */
	result?: Record<string, unknown>;
	/** worker が上げた出力のファイル（`output_0` 〜） */
	outputs: Record<string, CmsFile>;
}

/** 試聴は待たされないように専用の枠（worker の `INTERACTIVE_QUEUE`）で実行する */
/** 待たせたくない短いジョブ（試聴・世界の lint）は interactive の枠で動かす */
const queueOf = (args: JobArgs) =>
	args.type === "previewVoice" || args.type === "lintWorld"
		? "interactive"
		: "default";

const jobsPath = { tenantId: CMS_TENANT, collectionId: "jobs" };

export const recordToJob = (record: CmsRecord): JobInfo => {
	const data = record.data as Record<string, unknown>;
	const args = (data.args ?? {}) as { type?: string };
	const outputs = Object.fromEntries(
		Object.entries(data).filter(([k]) => k.startsWith("output_")),
	) as Record<string, CmsFile>;
	return {
		id: record.id,
		name: args.type ?? "unknown",
		status: data.status as JobStatus,
		error: data.error as string | undefined,
		createdAt: record.created_at ?? undefined,
		finishedAt: data.finished_at as string | undefined,
		traceId: data.trace_id as string | undefined,
		usage: data.usage as TokenUsage | undefined,
		result: data.result as Record<string, unknown> | undefined,
		outputs,
	};
};

/** ジョブを積む（CMS の `jobs` に自分のレコードとして作る）。ジョブの ID を返す */
export const enqueueJob = async (args: JobArgs): Promise<string> => {
	const { data, response } = await cmsFetch.POST(
		"/t/{tenantId}/records/{collectionId}",
		{
			params: { path: jobsPath },
			body: {
				data: toRecordData({ args, status: "queued", queue: queueOf(args) }),
			},
		},
	);
	if (!data) {
		throw new Error(`ジョブの投入に失敗しました (${response.status})`);
	}
	return data.id;
};

/** ジョブを 1 件読む */
export const fetchJob = async (
	id: string,
	signal?: AbortSignal,
): Promise<JobInfo> => {
	const { data, response } = await cmsFetch.GET(
		"/t/{tenantId}/records/{collectionId}/{recordId}",
		{ params: { path: { ...jobsPath, recordId: id } }, signal },
	);
	if (!data) {
		throw new Error(`ジョブの取得に失敗しました (${response.status})`);
	}
	return recordToJob(data);
};

const sleep = (ms: number, signal?: AbortSignal) =>
	new Promise<void>((resolve, reject) => {
		const timer = setTimeout(resolve, ms);
		signal?.addEventListener("abort", () => {
			clearTimeout(timer);
			reject(signal.reason);
		});
	});

/** 試聴のジョブを待つ上限（worker の試聴のタイムアウト 5 分と、待ち行列の分） */
const PREVIEW_WAIT_MS = 6 * 60 * 1000;

/** ジョブが終わるまで待つ。失敗したら・`timeoutMs` を過ぎたらエラーにする */
export const waitForJob = async (
	id: string,
	signal?: AbortSignal,
	timeoutMs = PREVIEW_WAIT_MS,
	intervalMs = 1000,
): Promise<JobInfo> => {
	const deadline = Date.now() + timeoutMs;
	for (;;) {
		if (Date.now() > deadline) {
			throw new Error(
				"時間内に終わりませんでした（worker が止まっているかもしれません）",
			);
		}
		const job = await fetchJob(id, signal);
		if (job.status === "succeeded") return job;
		if (job.status === "failed") {
			throw new Error(job.error ?? "ジョブが失敗しました");
		}
		await sleep(intervalMs, signal);
	}
};

/** 試聴の 1 テイク（worker の `previewVoice` の結果） */
export interface VoicePreviewTake {
	/** このテイクの seed。参照音声にするときに声の seed にする */
	seed: number;
	blob: Blob;
	elapsedMs: number;
}

/** 試聴の本文の上限（worker の `MAX_PREVIEW_TEXT_CHARS`） */
export const MAX_PREVIEW_TEXT_CHARS = 600;
/** テイク数の上限（worker の `MAX_PREVIEW_TAKES`） */
export const MAX_PREVIEW_TAKES = 4;

/**
 * 声の試聴を作る（`previewVoice` のジョブ。声の持ち主だけ）。
 * text を省略すると worker の既定の本文（数文）になる。音声はジョブの出力に置かれ、しばらくすると消える
 */
export const createVoicePreviews = async (
	voiceId: string,
	body: { text?: string; count?: number },
	signal?: AbortSignal,
): Promise<VoicePreviewTake[]> => {
	const id = await enqueueJob({ type: "previewVoice", voiceId, ...body });
	const job = await waitForJob(id, signal).catch((err) => {
		if (signal?.aborted) throw err;
		throw new Error(
			`試聴の生成に失敗しました: ${err instanceof Error ? err.message : err}`,
		);
	});
	const takes = (job.result?.takes ?? []) as {
		seed: number;
		field: string;
		elapsedMs: number;
	}[];
	return Promise.all(
		takes.map(async (t) => {
			const file = job.outputs[t.field];
			if (!file) throw new Error(`試聴の音声がありません (${t.field})`);
			return {
				seed: t.seed,
				blob: await fetchCmsFile(file.url),
				elapsedMs: t.elapsedMs,
			};
		}),
	);
};

/**
 * 自分のジョブを新しい順に取得する（ログインが要る）。CMS の read: owner で自分のジョブだけ返る。
 * 試聴（queue `interactive`）は声の画面で見るので出さない
 */
export const fetchJobs = async (): Promise<JobInfo[]> => {
	const { data, response } = await cmsFetch.GET(
		"/t/{tenantId}/records/{collectionId}",
		{
			params: {
				path: jobsPath,
				query: {
					filter: ["queue:eq:default"],
					sort: "created_at",
					order: "desc",
					limit: 100,
				},
			},
		},
	);
	if (!data) {
		throw new Error(`ジョブ一覧の取得に失敗しました (${response.status})`);
	}
	return data.map(recordToJob);
};

const JOBS_QUERY_KEY = ["jobs"];

export const useJobs = () =>
	useQuery({
		queryKey: JOBS_QUERY_KEY,
		queryFn: fetchJobs,
		refetchInterval: 5000,
	});

export const useEnqueueJob = () => {
	const queryClient = useQueryClient();
	return useMutation({
		mutationFn: enqueueJob,
		onSuccess: () =>
			queryClient.invalidateQueries({ queryKey: JOBS_QUERY_KEY }),
	});
};
