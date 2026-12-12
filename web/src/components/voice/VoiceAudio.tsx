import { Button } from "@/components/ui/button";
import { useCmsFileUrl } from "@/hooks/useCmsFileUrl";
import {
	$cms,
	CMS_TENANT,
	type CmsFile,
	MAX_FILE_SIZE,
	audioContentType,
	fileToBase64,
	type imageContentType,
} from "@/lib/cms_client";
import { cn } from "@/lib/utils";
import { useQueryClient } from "@tanstack/react-query";
import type * as React from "react";
import { useRef, useState } from "react";

/** CMS に保存した音声を再生する (認証付きで取得して Blob URL にする) */
export function CmsAudio({ file }: { file?: CmsFile }) {
	const url = useCmsFileUrl(file?.url);
	if (!file) {
		return null;
	}
	if (!url) {
		return <span className="text-sm text-muted-foreground">読み込み中</span>;
	}
	// biome-ignore lint/a11y/useMediaCaption: 試聴用の音声に字幕は無い
	return <audio controls src={url} />;
}

type UploadContentType =
	| NonNullable<ReturnType<typeof audioContentType>>
	| NonNullable<ReturnType<typeof imageContentType>>;

/** 声のファイルのフィールド */
export type VoiceFileField = "ref_audio" | "sample" | "icon";

/** 声のファイルのフィールドのアップロード・削除 (`/images/{field}`) */
export function useVoiceFile(voiceId: string, field: VoiceFileField) {
	const queryClient = useQueryClient();
	const upload = $cms.useMutation(
		"post",
		"/t/{tenantId}/records/{collectionId}/{recordId}/images/{fieldName}",
	);
	const remove = $cms.useMutation(
		"delete",
		"/t/{tenantId}/records/{collectionId}/{recordId}/images/{fieldName}",
	);
	const path = {
		tenantId: CMS_TENANT,
		collectionId: "voices",
		recordId: voiceId,
		fieldName: field,
	};
	// 声のレコード (ファイルのフィールドが書き換わる) を取り直す
	const refresh = () => queryClient.invalidateQueries();

	return {
		/** 上限を超える・形式が違うときはエラーの文言を返す */
		upload: async (
			file: File,
			contentType: UploadContentType | null,
			formatError: string,
		): Promise<string | undefined> => {
			if (!contentType) {
				return formatError;
			}
			if (file.size > MAX_FILE_SIZE) {
				return `ファイルが大きすぎます (上限 ${MAX_FILE_SIZE / 1024 / 1024}MB)`;
			}
			await upload.mutateAsync({
				params: { path },
				body: {
					data: await fileToBase64(file),
					content_type: contentType,
					filename: file.name,
				},
			});
			await refresh();
		},
		remove: async () => {
			await remove.mutateAsync({ params: { path } });
			await refresh();
		},
		isUploading: upload.isPending,
		isRemoving: remove.isPending,
	};
}

/** 再生の三角 */
function PlayIcon() {
	return (
		<svg
			viewBox="0 0 12 12"
			className="h-3 w-3 translate-x-px"
			fill="currentColor"
			aria-hidden="true"
		>
			<path d="M2.5 1.2v9.6L10.5 6z" />
		</svg>
	);
}

/** 停止の四角 */
function StopIcon() {
	return (
		<svg
			viewBox="0 0 12 12"
			className="h-3 w-3"
			fill="currentColor"
			aria-hidden="true"
		>
			<rect x="2" y="2" width="8" height="8" rx="1" />
		</svg>
	);
}

interface PlayToggleProps
	extends Omit<React.ButtonHTMLAttributes<HTMLButtonElement>, "children"> {
	playing: boolean;
}

/** 丸い再生・停止のボタン (36px)。再生中は teal で塗る */
export function PlayToggle({ playing, className, ...props }: PlayToggleProps) {
	return (
		<button
			type="button"
			className={cn(
				"inline-flex h-9 w-9 shrink-0 items-center justify-center rounded-full border transition-colors disabled:pointer-events-none disabled:opacity-55",
				playing
					? "border-transparent bg-brand text-foreground"
					: "border-input text-foreground hover:border-brand hover:text-brand-ink",
				className,
			)}
			aria-pressed={playing}
			{...props}
		>
			{playing ? <StopIcon /> : <PlayIcon />}
		</button>
	);
}

/** Blob URL などの音声を丸いボタンで再生・停止する */
export function UrlPlayButton({
	url,
	label = "再生",
	className,
}: {
	url: string | null;
	label?: string;
	className?: string;
}) {
	const audio = useRef<HTMLAudioElement>(null);
	const [playing, setPlaying] = useState(false);
	const toggle = () => {
		const el = audio.current;
		if (!el) return;
		if (el.paused) {
			el.currentTime = 0;
			el.play().catch(() => setPlaying(false));
		} else {
			el.pause();
		}
	};
	return (
		<>
			<PlayToggle
				playing={playing}
				disabled={!url}
				onClick={toggle}
				aria-label={playing ? "停止" : label}
				className={className}
			/>
			{url && (
				// biome-ignore lint/a11y/useMediaCaption: 試聴用の音声に字幕は無い
				<audio
					ref={audio}
					src={url}
					onPlay={() => setPlaying(true)}
					onPause={() => setPlaying(false)}
					onEnded={() => setPlaying(false)}
				/>
			)}
		</>
	);
}

/** CMS に保存した音声の再生・停止の丸いボタン */
export function CmsPlayButton({
	file,
	className,
}: { file?: CmsFile; className?: string }) {
	const url = useCmsFileUrl(file?.url);
	if (!file) {
		return null;
	}
	return <UrlPlayButton url={url} label="試聴" className={className} />;
}

/** ファイルの形式と大きさ (例: `wav、1.2 MB`) */
export const describeFile = (file: CmsFile): string => {
	const type = file.content_type.split("/")[1]?.replace(/^x-/, "") ?? "";
	const size =
		file.size >= 1024 * 1024
			? `${(file.size / 1024 / 1024).toFixed(1)} MB`
			: `${Math.max(1, Math.round(file.size / 1024))} KB`;
	return type ? `${type}、${size}` : size;
};

interface VoiceAudioFieldProps {
	voiceId: string;
	field: "ref_audio" | "sample";
	label: string;
	/** 補足 (ラベルの下の小さい文字) */
	hint?: React.ReactNode;
	/** 未設定のときの文言 */
	emptyText?: string;
	file?: CmsFile;
	editable: boolean;
}

/** 声の音声のフィールド (参照音声・試聴用の音声) の 1 行: 再生、状態、置き換え・削除 */
export function VoiceAudioField(props: VoiceAudioFieldProps) {
	const voiceFile = useVoiceFile(props.voiceId, props.field);
	const input = useRef<HTMLInputElement>(null);
	const [error, setError] = useState<string>();

	const handleFile = async (file: File) => {
		setError(undefined);
		setError(
			await voiceFile.upload(
				file,
				audioContentType(file),
				"wav か mp3 のファイルを選んでください",
			),
		);
	};

	const inputId = `voice-file-${props.field}`;
	let status: string;
	if (voiceFile.isUploading) {
		status = "アップロード中";
	} else if (props.file) {
		status = describeFile(props.file);
	} else {
		status = props.emptyText ?? "未設定";
	}

	return (
		<div className="grid gap-1.5">
			<span className="text-sm font-medium">{props.label}</span>
			<div className="flex min-h-9 items-center gap-3 text-sm">
				{props.file && <CmsPlayButton file={props.file} />}
				<span
					className={cn(
						"min-w-0 flex-1 truncate tabular-nums",
						props.file && !voiceFile.isUploading
							? "text-foreground/80"
							: "text-muted-foreground",
					)}
				>
					{status}
				</span>
				{props.editable && (
					<>
						<input
							ref={input}
							id={inputId}
							type="file"
							className="hidden"
							accept="audio/wav,audio/x-wav,audio/mpeg,.wav,.mp3"
							disabled={voiceFile.isUploading}
							onChange={(e) => {
								const file = e.target.files?.[0];
								e.target.value = "";
								if (file) {
									handleFile(file).catch((err) => setError(String(err)));
								}
							}}
						/>
						<Button
							type="button"
							variant={props.file ? "ghost" : "outline"}
							size="sm"
							disabled={voiceFile.isUploading}
							onClick={() => input.current?.click()}
						>
							{props.file ? "置き換える" : "ファイルを選ぶ"}
						</Button>
						{props.file && (
							<Button
								type="button"
								variant="destructive"
								size="sm"
								disabled={voiceFile.isRemoving}
								onClick={() =>
									voiceFile.remove().catch((err) => setError(String(err)))
								}
							>
								削除
							</Button>
						)}
					</>
				)}
			</div>
			{props.hint && (
				<span className="text-xs text-muted-foreground">{props.hint}</span>
			)}
			{error && <span className="text-xs text-destructive">{error}</span>}
		</div>
	);
}
