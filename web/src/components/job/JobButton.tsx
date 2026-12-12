import { Button, type ButtonProps } from "@/components/ui/button";
import { type JobArgs, useEnqueueJob } from "@/lib/worker_client";

interface JobButtonProps {
	args: JobArgs;
	label: string;
	disabled?: boolean;
	variant?: ButtonProps["variant"];
	size?: ButtonProps["size"];
	/** 押せない理由 (title に出す) */
	disabledReason?: string;
}

/** worker にジョブを投入するボタンと結果の一言 */
export function JobButton({
	args,
	label,
	disabled,
	variant = "outline",
	size = "sm",
	disabledReason,
}: JobButtonProps) {
	const enqueue = useEnqueueJob();
	return (
		<span className="inline-flex items-center gap-2">
			{enqueue.isSuccess && (
				<span className="text-xs text-brand-ink">投入しました</span>
			)}
			{enqueue.isError && (
				<span className="text-xs text-destructive">投入に失敗しました</span>
			)}
			<Button
				type="button"
				variant={variant}
				size={size}
				disabled={disabled || enqueue.isPending}
				title={disabled ? disabledReason : undefined}
				onClick={() => enqueue.mutate(args)}
			>
				{label}
			</Button>
		</span>
	);
}
