import { Button } from "@/components/ui/button";
import { VoiceAudioField } from "@/components/voice/VoiceAudio";
import {
	VOICE_INPUT_KEYS,
	VoiceForm,
	type VoiceInput,
	voiceInputToData,
} from "@/components/voice/VoiceForm";
import { VoiceIconEditor } from "@/components/voice/VoiceIcon";
import { VoicePreview } from "@/components/voice/VoicePreview";
import { useSession } from "@/hooks/useSession";
import {
	$cms,
	CMS_TENANT,
	isOwner,
	recordToPodcast,
	recordToVoice,
	toRecordData,
} from "@/lib/cms_client";
import { Link, createLazyFileRoute, useNavigate } from "@tanstack/react-router";

export const Route = createLazyFileRoute("/voices/$voiceId")({
	component: VoiceDetail,
});

export function VoiceDetail() {
	const navigate = useNavigate();
	const { voiceId } = Route.useParams();
	const { userId } = useSession();
	const path = {
		tenantId: CMS_TENANT,
		collectionId: "voices",
		recordId: voiceId,
	};
	const { data: record, refetch } = $cms.useQuery(
		"get",
		"/t/{tenantId}/records/{collectionId}/{recordId}",
		{ params: { path } },
	);
	const updateVoice = $cms.useMutation(
		"put",
		"/t/{tenantId}/records/{collectionId}/{recordId}",
	);
	const { data: podcastRecords } = $cms.useQuery(
		"get",
		"/t/{tenantId}/records/{collectionId}",
		{ params: { path: { tenantId: CMS_TENANT, collectionId: "podcasts" } } },
	);
	const deleteVoice = $cms.useMutation(
		"delete",
		"/t/{tenantId}/records/{collectionId}/{recordId}",
	);

	if (!record) {
		return null;
	}
	const voice = recordToVoice(record);
	const editable = isOwner(voice, userId);
	// この声を配役に使っている番組 (削除すると音声生成が失敗する)
	const castIn = (podcastRecords ?? [])
		.map(recordToPodcast)
		.filter((p) => Object.values(p.cast).includes(voice.slug));

	const handleSubmit = async (input: VoiceInput) => {
		// data は丸ごと置き換わるため、ファイルのフィールド (ref_audio / sample / icon) を保って入れ直す
		const current = { ...((record.data ?? {}) as Record<string, unknown>) };
		for (const key of VOICE_INPUT_KEYS) {
			delete current[key];
		}
		await updateVoice.mutateAsync({
			params: { path },
			body: { data: toRecordData({ ...current, ...voiceInputToData(input) }) },
		});
		await refetch();
	};

	/** 試聴のテイクを参照音声にするとき、声の seed をそのテイクの seed にする (ファイルのフィールドは保つ) */
	const handleSetSeed = async (seed: number) => {
		const { data: latest } = await refetch();
		const current = {
			...(((latest ?? record).data ?? {}) as Record<string, unknown>),
		};
		await updateVoice.mutateAsync({
			params: { path },
			body: { data: toRecordData({ ...current, seed }) },
		});
		await refetch();
	};

	const handleDelete = async () => {
		const warning =
			castIn.length > 0
				? `\n${castIn.map((p) => p.title).join("、")} の配役に使われています。削除すると、配役を直すまで音声を生成できません。`
				: "";
		if (!confirm(`声「${voice.name}」を削除しますか?${warning}`)) {
			return;
		}
		await deleteVoice.mutateAsync({ params: { path } });
		if (userId) {
			navigate({
				to: "/users/$userId",
				params: { userId },
				search: { tab: "voices" },
			});
		} else {
			navigate({ to: "/" });
		}
	};

	return (
		<div className="mx-auto max-w-xl px-6 pt-16 pb-32">
			{userId && (
				<Link
					to="/users/$userId"
					params={{ userId }}
					search={{ tab: "voices" }}
					className="text-sm text-muted-foreground hover:text-foreground"
				>
					マイページ
				</Link>
			)}
			<div className="mt-3 flex items-start gap-4">
				<VoiceIconEditor
					voiceId={voiceId}
					file={voice.icon}
					name={voice.name}
					editable={editable}
				/>
				<h1 className="m-0 min-w-0 flex-1 self-center truncate text-2xl font-semibold tracking-tight">
					{voice.name}
				</h1>
				{editable && (
					<Button
						type="submit"
						form="voice-form"
						className="self-center"
						disabled={updateVoice.isPending}
					>
						保存
					</Button>
				)}
			</div>

			{(!voice.voice_id && !voice.ref_audio) || castIn.length > 0 ? (
				<div className="mt-6 grid gap-1 text-sm text-warn">
					{!voice.voice_id && !voice.ref_audio && (
						<p>
							voice_id
							も参照音声も無いので、この声では音声を生成できません。参照音声をアップロードするか、voice_id
							を設定してください (irodori で参照音声を使わないなら{" "}
							<code>none</code>)
						</p>
					)}
					{castIn.length > 0 && (
						<p>
							{castIn.map((p) => p.title).join("、")}{" "}
							の配役に使われています。削除すると、配役を直すまで音声を生成できません
						</p>
					)}
				</div>
			) : null}

			<div className="mt-8">
				{editable ? (
					// フォームは初期値を state に写すので、試聴のテイクで seed が変わったら作り直す
					// (古い seed のまま保存して、テイクの seed を戻してしまわないように)
					<VoiceForm
						key={voice.seed ?? "none"}
						id="voice-form"
						value={voice}
						onSubmit={handleSubmit}
						files={
							<>
								<VoiceAudioField
									voiceId={voiceId}
									field="ref_audio"
									label="参照音声"
									emptyText="未設定。wav か mp3、20〜30 秒以上"
									hint="声の複製の元。OpenAI 互換のエンジンに同期し、あれば voice_id と caption より優先する。きれいな音声ほど安定する。権利と本人の同意がある音声だけ"
									file={voice.ref_audio}
									editable
								/>
								<VoiceAudioField
									voiceId={voiceId}
									field="sample"
									label="試聴用の音声"
									hint="声の一覧で再生する短い音声"
									file={voice.sample}
									editable
								/>
							</>
						}
					/>
				) : (
					<div className="grid gap-6">
						<div className="grid gap-1.5 text-sm">
							<span className="font-medium">slug</span>
							<span className="font-mono text-foreground/80">{voice.slug}</span>
						</div>
						<div className="grid gap-1.5 text-sm">
							<span className="font-medium">エンジン</span>
							<span className="text-foreground/80">{voice.engine}</span>
						</div>
						<VoiceAudioField
							voiceId={voiceId}
							field="sample"
							label="試聴用の音声"
							file={voice.sample}
							editable={false}
						/>
					</div>
				)}
			</div>

			{editable && (
				<div className="mt-10">
					<VoicePreview voiceId={voiceId} onSetSeed={handleSetSeed} />
				</div>
			)}

			{editable && (
				<div className="mt-10 border-t border-border pt-6">
					<Button
						type="button"
						variant="destructive"
						className="-ml-4"
						disabled={deleteVoice.isPending}
						onClick={() => {
							handleDelete();
						}}
					>
						声を削除
					</Button>
				</div>
			)}
		</div>
	);
}
