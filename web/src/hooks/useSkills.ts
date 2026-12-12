import { $cms, CMS_TENANT, recordToSkill } from "@/lib/cms_client";

/** 自分の skill の一覧。skills は持ち主しか読めないので、自分の skill だけが返る */
export const useSkills = (enabled = true) => {
	const { data: records, isPending } = $cms.useQuery(
		"get",
		"/t/{tenantId}/records/{collectionId}",
		{ params: { path: { tenantId: CMS_TENANT, collectionId: "skills" } } },
		{ enabled },
	);
	return {
		list: (records ?? []).map(recordToSkill),
		isPending: enabled && isPending,
	};
};
