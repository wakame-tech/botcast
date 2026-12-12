import { $cms, CMS_TENANT, type Voice, recordToVoice } from "@/lib/cms_client";

/**
 * 声の一覧 (slug → 声)。voices は所有者しか読めないので、自分の声だけが返る。
 * `enabled` が false なら取得しない
 */
export const useVoices = (enabled = true) => {
	const { data: records, isPending } = $cms.useQuery(
		"get",
		"/t/{tenantId}/records/{collectionId}",
		{
			params: { path: { tenantId: CMS_TENANT, collectionId: "voices" } },
		},
		{ enabled },
	);
	const voices = (records ?? []).map(recordToVoice);
	return {
		voices: new Map<string, Voice>(voices.map((v) => [v.slug, v])),
		list: voices,
		isPending: enabled && isPending,
	};
};
