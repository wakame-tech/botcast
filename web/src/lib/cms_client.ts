import { clearToken, getToken } from "@/hooks/useSession";
import createFetchClient, { type Middleware } from "openapi-fetch";
import createClient from "openapi-react-query";
import type { Section } from "./api_client";
import type { components, paths } from "./cms_api";

export type CmsRecord = components["schemas"]["Record_"];

/** 定期実行の台本の作り方。無ければ `script` */
export type ScheduleGenerator = "script" | "llm";

export interface PodcastSchedule {
	/** Quartz 形式 7 フィールド (秒 分 時 日 月 曜日 年)、UTC */
	cron: string;
	/** 台本の作り方 (無ければ `script`) */
	generator?: ScheduleGenerator;
	/** `script` のとき必須 */
	script_id?: string;
	enabled: boolean;
	/** スクリプトに渡す引数の値 (スクリプトの `arguments` JSON Schema に従う) */
	arguments?: Record<string, unknown>;
	/** `llm` のときの LLM への指示 (任意。無ければ番組の題名・説明と skill で書く) */
	prompt?: string;
	/** 事前に取得して台本の材料にする URL (worker が `fetch_allowed_hosts` のホストだけ取得する) */
	sources?: string[];
}

/** 定期実行で生成できる設定か (worker の `ScheduleConfig::is_runnable` と同じ条件) */
export function isScheduleRunnable(schedule?: PodcastSchedule): boolean {
	if (!schedule) return false;
	if (schedule.generator === "llm") return true;
	return !!schedule.script_id;
}

/** worker が取得してよいホスト (CMS の `fetch_allowed_hosts`。管理者が編集する) */
export interface FetchAllowedHost {
	id: string;
	host: string;
	enabled: boolean;
	description?: string;
}

export function recordToFetchAllowedHost(record: CmsRecord): FetchAllowedHost {
	const d = record.data as Record<string, unknown>;
	return {
		id: record.id,
		host: d.host as string,
		enabled: (d.enabled as boolean) ?? false,
		description: d.description as string | undefined,
	};
}

/** 台本生成の LLM に読ませる skill の読み込み元 (worker の `SkillSource`) */
export type SkillSource =
	| { source: "builtin" }
	| {
			source: "github";
			repo: string;
			ref?: string;
			path?: string;
			include?: string[];
			/** 本文を最初から LLM に渡す (読み飛ばされては困る方針など) */
			always?: boolean;
			/** 持ち主の GitHub のトークン (マイページの設定) で読む非公開 repo */
			private?: boolean;
	  }
	| {
			/** 自分の skill (CMS の `skills`。持ち主だけが読める) */
			source: "cms";
			skill_id: string;
			always?: boolean;
	  };

/** 自分の skill (CMS の `skills`。台本生成の LLM の手引き。持ち主だけが読める) */
export interface UserSkill {
	id: string;
	/** 英小文字・数字・ハイフン */
	name: string;
	/** いつ読むかが分かる 1 行の説明 (LLM に一覧として見せる) */
	description: string;
	/** 本文 (Markdown) */
	body: string;
	owner_id: string | null;
}

export function recordToSkill(record: CmsRecord): UserSkill {
	const d = record.data as Record<string, unknown>;
	return {
		id: record.id,
		name: (d.name as string) ?? "",
		description: (d.description as string) ?? "",
		body: (d.body as string) ?? "",
		owner_id: record.owner_id,
	};
}

/**
 * 番組の skill: 読み込み元のリスト (上から重ね、同じ名前は下が優先)。
 * 無ければ組み込みだけ (`[{ source: "builtin" }]`)、空なら skill を使わない
 */
export type PodcastSkills = SkillSource[];

/** 組み込みの skill (worker の `crates/worker/skills/`) */
export const BUILTIN_SKILL_NAMES = ["script-writing", "using-sources"];

/** 配役: 台本の `speaker` に書く別名 → 声 (voices) の slug */
export type Cast = Record<string, string>;

export interface Podcast {
	id: string;
	title: string;
	icon: string;
	description: string;
	/** 所有者 (JWT の sub)。CMS のレコードの owner_id */
	owner_id: string | null;
	schedule?: PodcastSchedule;
	cast: Cast;
	skills?: PodcastSkills;
}

/** CMS に保存したファイルのフィールド (`/images/{field}` のアップロードで CMS が書き込む) */
export interface CmsFile {
	pointer: string;
	content_type: string;
	size: number;
	url: string;
}

export interface VoiceParams {
	speed?: number;
	pitch?: number;
	intonation?: number;
	volume?: number;
	/** エンジンごとの素通しの値 */
	extra?: Record<string, unknown>;
}

/** 声 (話者) のマスタ。worker の TTS エンジンの設定名 `engine` と、エンジンの声 `voice_id` を持つ */
export interface Voice {
	id: string;
	slug: string;
	name: string;
	engine: string;
	/** VOICEVOX 互換はスタイル ID、OpenAI 互換は voice 名。参照音声を使う場合は省略できる */
	voice_id?: string;
	/** VOICEVOX 互換で使う、style の名前 → スタイル ID */
	styles?: Record<string, string>;
	ref_audio?: CmsFile;
	params?: VoiceParams;
	seed?: number;
	caption?: string;
	/** 試聴用の音声 */
	sample?: CmsFile;
	/** アイコン画像 */
	icon?: CmsFile;
	owner_id: string | null;
}

export interface Episode {
	id: string;
	title: string;
	podcast_id: string;
	description: string;
	audio_url?: string;
	srt_url?: string;
	sections: Section[];
	duration_sec?: number;
	owner_id: string | null;
	/** 作成日時 (公開日として出す) */
	created_at: string | null;
}

export interface Script {
	id: string;
	title: string;
	description: string;
	template: string;
	arguments: Record<string, unknown>;
	owner_id: string | null;
}

export interface Mail {
	id: string;
	episode_id: string;
	radio_name: string;
	body: string;
	owner_id: string | null;
}

/** LLM のモデル (CMS の `llm_models`。管理者が編集する) */
export interface LlmModel {
	id: string;
	model_id: string;
	name: string;
	provider: string;
	default: boolean;
	enabled: boolean;
	order: number;
}

/** ユーザーの設定 (CMS の `user_settings`。本人だけが読み書きする。API キーは置かない) */
export interface UserSettings {
	id: string;
	/** 台本生成などで使う LLM のモデル (`llm_models` のレコード ID)。無ければ既定のモデル */
	llm_model?: string;
}

export function recordToLlmModel(record: CmsRecord): LlmModel {
	const d = record.data as Record<string, unknown>;
	return {
		id: record.id,
		model_id: d.model_id as string,
		name: (d.name as string) ?? (d.model_id as string),
		provider: d.provider as string,
		default: (d.default as boolean) ?? false,
		enabled: (d.enabled as boolean) ?? false,
		order: (d.order as number) ?? 0,
	};
}

export function recordToUserSettings(record: CmsRecord): UserSettings {
	const d = record.data as Record<string, unknown>;
	return {
		id: record.id,
		llm_model: d.llm_model as string | undefined,
	};
}

export function recordToMail(record: CmsRecord): Mail {
	const d = record.data as Record<string, unknown>;
	return {
		id: record.id,
		episode_id: d.episode_id as string,
		radio_name: (d.radio_name as string) ?? "",
		body: (d.body as string) ?? "",
		owner_id: record.owner_id,
	};
}

export function recordToPodcast(record: CmsRecord): Podcast {
	const d = record.data as Record<string, unknown>;
	return {
		id: record.id,
		title: d.title as string,
		icon: d.icon as string,
		description: (d.description as string) ?? "",
		owner_id: record.owner_id,
		schedule: d.schedule as PodcastSchedule | undefined,
		cast: (d.cast as Cast | undefined) ?? {},
		skills: d.skills as PodcastSkills | undefined,
	};
}

export function recordToVoice(record: CmsRecord): Voice {
	const d = record.data as Record<string, unknown>;
	return {
		id: record.id,
		slug: d.slug as string,
		name: d.name as string,
		engine: d.engine as string,
		voice_id: d.voice_id as string | undefined,
		styles: d.styles as Record<string, string> | undefined,
		ref_audio: d.ref_audio as CmsFile | undefined,
		params: d.params as VoiceParams | undefined,
		seed: d.seed as number | undefined,
		caption: d.caption as string | undefined,
		sample: d.sample as CmsFile | undefined,
		icon: d.icon as CmsFile | undefined,
		owner_id: record.owner_id,
	};
}

export function recordToEpisode(record: CmsRecord): Episode {
	const d = record.data as Record<string, unknown>;
	return {
		id: record.id,
		title: d.title as string,
		podcast_id: d.podcast_id as string,
		description: (d.description as string) ?? "",
		audio_url: d.audio_url as string | undefined,
		srt_url: d.srt_url as string | undefined,
		sections: (d.sections as Section[]) ?? [],
		duration_sec: d.duration_sec as number | undefined,
		owner_id: record.owner_id,
		created_at: record.created_at,
	};
}

export function recordToScript(record: CmsRecord): Script {
	const d = record.data as Record<string, unknown>;
	return {
		id: record.id,
		title: d.title as string,
		description: (d.description as string) ?? "",
		template: (d.template as string) ?? "",
		arguments: (d.arguments as Record<string, unknown>) ?? {},
		owner_id: record.owner_id,
	};
}

/** サインイン中のユーザーがレコードの所有者か（編集・削除の導線を出すか） */
export function isOwner(
	record: { owner_id: string | null },
	userId: string | null,
): boolean {
	return userId !== null && record.owner_id === userId;
}

export function toRecordData(
	data: Record<string, unknown>,
): Record<string, never> {
	return data as unknown as Record<string, never>;
}

export const CMS_URL = import.meta.env.VITE_CMS_URL ?? "http://localhost:3002";

/**
 * botcast-cms のテナント。CMS はマルチテナントで、全エンドポイントが
 * `/t/{tenantId}/...` 配下にある。botcast が話す相手は常に自分のテナント 1 つ。
 */
export const CMS_TENANT = import.meta.env.VITE_CMS_TENANT ?? "botcast";

const authMiddleware: Middleware = {
	async onRequest({ request }) {
		const token = getToken();
		if (token) {
			request.headers.set("Authorization", `Bearer ${token}`);
		}
		return request;
	},
	async onResponse({ response }) {
		// トークン失効時はサインイン画面へ戻す
		if (response.status === 401) {
			clearToken();
			if (window.location.pathname !== "/signin") {
				window.location.assign("/signin");
			}
		}
		return response;
	},
};

// botcast-cms の collection ID は自動採番のため、名前 → ID の対応を引いて解決する
let collectionIds: Promise<Map<string, string>> | null = null;

const fetchCollectionIds = async (): Promise<Map<string, string>> => {
	const token = getToken();
	const res = await fetch(`${CMS_URL}/t/${CMS_TENANT}/collections`, {
		headers: token ? { Authorization: `Bearer ${token}` } : {},
	});
	if (!res.ok) {
		throw new Error(`failed to list collections: ${res.status}`);
	}
	const collections = (await res.json()) as { id: string; name: string }[];
	return new Map(
		collections.map((c) => [c.name, c.id.replace(/^collection:/, "")]),
	);
};

const resolveCollectionId = async (name: string): Promise<string> => {
	collectionIds ??= fetchCollectionIds();
	let ids = await collectionIds.catch(() => null);
	if (!ids?.has(name)) {
		// 取得失敗・後から作られた collection に備えて一度だけ取り直す
		collectionIds = fetchCollectionIds();
		ids = await collectionIds.catch(() => null);
	}
	return ids?.get(name) ?? name;
};

const collectionNameMiddleware: Middleware = {
	async onRequest({ request, schemaPath }) {
		if (!schemaPath.startsWith("/t/{tenantId}/records/{collectionId}")) {
			return request;
		}
		const url = new URL(request.url);
		const match = url.pathname.match(/^(.*\/records\/)([^/]+)(.*)$/);
		if (!match) {
			return request;
		}
		const [, prefix = "", name = "", rest = ""] = match;
		const id = await resolveCollectionId(decodeURIComponent(name));
		url.pathname = `${prefix}${encodeURIComponent(id)}${rest}`;
		// body をストリームのまま引き継ぐと送信に失敗するため、Blob に読み出して作り直す
		const hasBody = request.method !== "GET" && request.method !== "HEAD";
		return new Request(url, {
			method: request.method,
			headers: request.headers,
			body: hasBody ? await request.blob() : undefined,
			signal: request.signal,
		});
	},
};

const fetchClient = createFetchClient<paths>({
	baseUrl: CMS_URL,
});
fetchClient.use(authMiddleware);
fetchClient.use(collectionNameMiddleware);

/** フックを使わずに CMS を呼ぶ（ジョブの投入・待ち合わせ） */
export const cmsFetch = fetchClient;

export const $cms = createClient(fetchClient);

/** CMS が受け付ける音声の MIME type (`audio/x-wav` などのブラウザの表記をそろえる) */
export const audioContentType = (
	file: File,
): "audio/wav" | "audio/mpeg" | null => {
	const type = file.type.toLowerCase();
	const name = file.name.toLowerCase();
	if (/wav/.test(type) || name.endsWith(".wav")) return "audio/wav";
	if (/mpeg|mp3/.test(type) || name.endsWith(".mp3")) return "audio/mpeg";
	return null;
};

/** アップロードする画像の Content-Type (対応していない形式なら null) */
export const imageContentType = (
	file: File,
): "image/png" | "image/jpeg" | "image/webp" | "image/gif" | null => {
	const type = file.type.toLowerCase();
	const name = file.name.toLowerCase();
	if (type === "image/png" || name.endsWith(".png")) return "image/png";
	if (type === "image/jpeg" || /\.jpe?g$/.test(name)) return "image/jpeg";
	if (type === "image/webp" || name.endsWith(".webp")) return "image/webp";
	if (type === "image/gif" || name.endsWith(".gif")) return "image/gif";
	return null;
};

/** アップロードするファイルの大きさの上限 (worker の `MAX_FILE_SIZE` と同じ値) */
export const MAX_FILE_SIZE = 20 * 1024 * 1024;

/** CMS が受け付けるファイルの形式 */
export type CmsFileContentType =
	components["schemas"]["UploadImageRequest"]["content_type"];

/** ファイルを置くフィールド (`collectionId` はコレクション名でもよい) */
export type CmsFileTarget = {
	collectionId: string;
	recordId: string;
	fieldName: string;
};

/**
 * ファイルをレコードのフィールドに保存する。
 * CMS がオブジェクトストレージ (R2) に置いていれば署名付き URL へ直接 PUT して `complete` で確定し、
 * できないとき (ローカル保存の CMS は 501、`upload-url` の無い CMS は 404/405、
 * バケットの CORS に PUT が無いなど PUT が通らない) は Base64 の JSON で送る
 */
export const uploadCmsFile = async (
	target: CmsFileTarget,
	file: File,
	contentType: CmsFileContentType,
): Promise<void> => {
	const path = { tenantId: CMS_TENANT, ...target };
	const signed = await cmsFetch.POST(
		"/t/{tenantId}/records/{collectionId}/{recordId}/images/{fieldName}/upload-url",
		{
			params: { path },
			body: { content_type: contentType, size: file.size },
		},
	);
	if (signed.data) {
		const put = await fetch(signed.data.url, {
			method: "PUT",
			// 署名付き URL はそれ自体が鍵なので、CMS のトークンは付けない
			headers: { "Content-Type": contentType },
			body: file,
		}).catch(() => null);
		if (put?.ok) {
			const done = await cmsFetch.POST(
				"/t/{tenantId}/records/{collectionId}/{recordId}/images/{fieldName}/complete",
				{ params: { path }, body: { content_type: contentType } },
			);
			if (!done.response.ok) {
				throw new Error(
					`Failed to upload ${target.fieldName}: ${done.response.status}`,
				);
			}
			return;
		}
	} else if (![404, 405, 501].includes(signed.response.status)) {
		throw new Error(
			`Failed to upload ${target.fieldName}: ${signed.response.status}`,
		);
	}
	const res = await cmsFetch.POST(
		"/t/{tenantId}/records/{collectionId}/{recordId}/images/{fieldName}",
		{
			params: { path },
			body: {
				data: await fileToBase64(file),
				content_type: contentType,
				filename: file.name,
			},
		},
	);
	if (!res.response.ok) {
		throw new Error(
			`Failed to upload ${target.fieldName}: ${res.response.status}`,
		);
	}
};

/** ファイルを Base64 にする (CMS のアップロードの形式) */
export const fileToBase64 = async (file: Blob): Promise<string> => {
	const bytes = new Uint8Array(await file.arrayBuffer());
	let binary = "";
	for (let i = 0; i < bytes.length; i += 0x8000) {
		binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
	}
	return btoa(binary);
};

/**
 * CMS が署名付き URL (`.../images/{field}/url`) を出せないと分かったら、以後は聞かずに Base64 で取る。
 * ローカル保存の CMS は 501、`/url` の無い古い CMS は 404 を返す
 */
let signedUrlUnsupported = false;

const cmsFileHeaders = (): HeadersInit => {
	const token = getToken();
	return token ? { Authorization: `Bearer ${token}` } : {};
};

/** 署名付き URL からファイルを取る。使えなければ `null` (呼ぶ側で Base64 の取得に戻る) */
const fetchCmsFileBySignedUrl = async (path: string): Promise<Blob | null> => {
	if (signedUrlUnsupported) return null;
	const res = await fetch(`${CMS_URL}/t/${CMS_TENANT}${path}/url`, {
		headers: cmsFileHeaders(),
	});
	if ([404, 405, 501].includes(res.status)) {
		signedUrlUnsupported = true;
		return null;
	}
	if (!res.ok) {
		throw new Error(`Failed to fetch ${path}: ${res.status}`);
	}
	const { url } =
		(await res.json()) as components["schemas"]["ImageUrlResponse"];
	try {
		// 署名付き URL はそれ自体が鍵なので、CMS のトークンは付けない
		const file = await fetch(url);
		return file.ok ? await file.blob() : null;
	} catch {
		// バケットの CORS が無いなど。CMS 経由の取得に戻る
		return null;
	}
};

/**
 * CMS に保存されたファイル (`/records/{c}/{r}/images/{field}`) を取得する。
 * ファイルの `url` はテナントの prefix を含まないので `/t/{tenant}` を付ける。
 * CMS がファイルをオブジェクトストレージ (R2) に置いていれば署名付き URL から直接取り、
 * そうでなければ Base64 の JSON (`GetImageResponse`) で取る
 */
export const fetchCmsFile = async (path: string): Promise<Blob> => {
	const direct = await fetchCmsFileBySignedUrl(path);
	if (direct) return direct;
	const res = await fetch(`${CMS_URL}/t/${CMS_TENANT}${path}`, {
		headers: cmsFileHeaders(),
	});
	if (!res.ok) {
		throw new Error(`Failed to fetch ${path}: ${res.status}`);
	}
	const { data, content_type } =
		(await res.json()) as components["schemas"]["GetImageResponse"];
	const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
	return new Blob([bytes], { type: content_type });
};
