import { Navigate, createLazyFileRoute } from "@tanstack/react-router";

export const Route = createLazyFileRoute("/podcasts/")({
	component: () => <Navigate to="/" replace />,
});
