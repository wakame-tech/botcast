import { Navigate, createLazyFileRoute } from "@tanstack/react-router";

export const Route = createLazyFileRoute("/scripts/$scriptId/edit")({
	component: EditScript,
});

/** 編集は `/scripts/$scriptId` に統合した。古いリンクのために転送だけする */
export function EditScript() {
	const { scriptId } = Route.useParams();
	return <Navigate to="/scripts/$scriptId" params={{ scriptId }} replace />;
}
