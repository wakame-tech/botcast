import { Button } from "@/components/ui/button";
import { useSession } from "@/hooks/useSession";
import { signInWithGoogle } from "@/lib/firebase";
import { createLazyFileRoute, useNavigate } from "@tanstack/react-router";
import { useState } from "react";

export const Route = createLazyFileRoute("/signin")({
	component: Signin,
});

function Signin() {
	const { saveToken } = useSession();
	const navigate = useNavigate();
	const [error, setError] = useState<string | null>(null);
	const [loading, setLoading] = useState(false);

	const handleSignIn = async () => {
		setLoading(true);
		setError(null);
		try {
			saveToken(await signInWithGoogle());
			navigate({ to: "/" });
		} catch {
			setError("サインインできませんでした。もう一度お試しください。");
		} finally {
			setLoading(false);
		}
	};

	return (
		<main className="mx-auto flex min-h-[80vh] max-w-sm flex-col justify-center px-6">
			<h1 className="m-0 text-3xl font-semibold tracking-tight">Botcast</h1>
			<p className="m-0 mt-2 text-sm text-muted-foreground">
				台本を書いて読み上げる、自分だけのポッドキャスト。
			</p>
			<Button
				size="lg"
				className="mt-8 w-full"
				onClick={handleSignIn}
				disabled={loading}
			>
				{loading ? "サインイン中…" : "Google でサインイン"}
			</Button>
			<p
				className="m-0 mt-3 min-h-5 text-sm text-destructive"
				aria-live="polite"
			>
				{error}
			</p>
		</main>
	);
}
