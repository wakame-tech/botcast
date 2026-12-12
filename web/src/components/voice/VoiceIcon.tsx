import { Button } from "@/components/ui/button";
import { useVoiceFile } from "@/components/voice/VoiceAudio";
import { useCmsFileUrl } from "@/hooks/useCmsFileUrl";
import { type CmsFile, imageContentType } from "@/lib/cms_client";
import { cn } from "@/lib/utils";
import { useRef, useState } from "react";

/** 声のアイコン。未設定 (や読み込み中) は名前の 1 文字目を灰色の丸に出す */
export function VoiceIcon({
	file,
	name,
	className,
}: { file?: CmsFile; name?: string; className?: string }) {
	const url = useCmsFileUrl(file?.url);
	const initial = name ? [...name.trim()][0] : undefined;
	return (
		<span
			className={cn(
				"inline-flex h-8 w-8 shrink-0 items-center justify-center overflow-hidden rounded-full bg-muted text-sm text-muted-foreground",
				className,
			)}
		>
			{url ? (
				<img src={url} alt="" className="h-full w-full object-cover" />
			) : (
				<span aria-hidden>{initial}</span>
			)}
		</span>
	);
}

interface VoiceIconEditorProps {
	voiceId: string;
	file?: CmsFile;
	name: string;
	editable: boolean;
}

/**
 * 声の画面の見出しの丸いアイコン (64px)。持ち主は押すとファイルを選んで画像をアップロード・置き換えでき、
 * 画像があれば小さい「削除」を出す
 */
export function VoiceIconEditor(props: VoiceIconEditorProps) {
	const voiceFile = useVoiceFile(props.voiceId, "icon");
	const input = useRef<HTMLInputElement>(null);
	const [error, setError] = useState<string>();

	const handleFile = async (file: File) => {
		setError(undefined);
		setError(
			await voiceFile.upload(
				file,
				imageContentType(file),
				"png・jpeg・webp・gif の画像を選んでください",
			),
		);
	};

	const icon = (
		<VoiceIcon
			file={props.file}
			name={props.name}
			className={cn(
				"h-16 w-16 text-2xl",
				voiceFile.isUploading && "opacity-55",
			)}
		/>
	);

	if (!props.editable) {
		return icon;
	}

	return (
		<div className="flex shrink-0 flex-col items-center gap-1">
			<input
				ref={input}
				type="file"
				className="hidden"
				accept="image/png,image/jpeg,image/webp,image/gif"
				disabled={voiceFile.isUploading}
				onChange={(e) => {
					const file = e.target.files?.[0];
					e.target.value = "";
					if (file) {
						handleFile(file).catch((err) => setError(String(err)));
					}
				}}
			/>
			<button
				type="button"
				className="rounded-full transition-opacity hover:opacity-80"
				disabled={voiceFile.isUploading}
				onClick={() => input.current?.click()}
				aria-label={props.file ? "アイコンを置き換える" : "アイコンを選ぶ"}
				title={props.file ? "アイコンを置き換える" : "アイコンを選ぶ"}
			>
				{icon}
			</button>
			{props.file && (
				<Button
					type="button"
					variant="ghost"
					size="sm"
					className="h-6 px-2 text-xs text-muted-foreground"
					disabled={voiceFile.isRemoving}
					onClick={() =>
						voiceFile.remove().catch((err) => setError(String(err)))
					}
				>
					削除
				</Button>
			)}
			{error && (
				<span className="max-w-32 text-center text-xs text-destructive">
					{error}
				</span>
			)}
		</div>
	);
}
