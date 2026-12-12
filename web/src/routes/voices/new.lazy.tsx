import { PageTitle } from "@/components/ui/field";
import {
	VoiceForm,
	type VoiceInput,
	voiceInputToData,
} from "@/components/voice/VoiceForm";
import { useSession } from "@/hooks/useSession";
import { $cms, CMS_TENANT, toRecordData } from "@/lib/cms_client";
import { Link, createLazyFileRoute, useNavigate } from "@tanstack/react-router";

export const Route = createLazyFileRoute("/voices/new")({
	component: NewVoice,
});

export function NewVoice() {
	const navigate = useNavigate();
	const { userId } = useSession();
	const newVoice = $cms.useMutation(
		"post",
		"/t/{tenantId}/records/{collectionId}",
	);

	const handleSubmit = async (input: VoiceInput) => {
		const record = await newVoice.mutateAsync({
			params: { path: { tenantId: CMS_TENANT, collectionId: "voices" } },
			body: { data: toRecordData(voiceInputToData(input)) },
		});
		// 参照音声・試聴用の音声は作成後の画面でアップロードする
		navigate({ to: "/voices/$voiceId", params: { voiceId: record.id } });
	};

	return (
		<div className="mx-auto max-w-xl px-6 pt-16 pb-32">
			<PageTitle
				back={
					userId && (
						<Link
							to="/users/$userId"
							params={{ userId }}
							search={{ tab: "voices" }}
							className="hover:text-foreground"
						>
							マイページ
						</Link>
					)
				}
			>
				声を作る
			</PageTitle>
			<p className="mt-2 text-sm text-muted-foreground">
				参照音声、試聴用の音声、アイコンは作ったあとの画面でアップロードします。参照音声は権利と本人の同意がある音声だけにしてください。
			</p>
			<div className="mt-8">
				<VoiceForm onSubmit={handleSubmit} submitLabel="作る" />
			</div>
		</div>
	);
}
