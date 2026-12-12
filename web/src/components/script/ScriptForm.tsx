import { Button } from "@/components/ui/button";
import { Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { ScriptInputSchema } from "@/lib/api_client";
import { zodResolver } from "@hookform/resolvers/zod";
import { useForm } from "react-hook-form";
import { z } from "zod";

/** JSON Schema として解釈できるオブジェクトの JSON 文字列か */
const isJsonObject = (text: string): boolean => {
	try {
		const v = JSON.parse(text);
		return typeof v === "object" && v !== null && !Array.isArray(v);
	} catch {
		return false;
	}
};

const ScriptFormSchema = ScriptInputSchema.extend({
	/** スクリプトが受け取る引数の JSON Schema (JSON 文字列) */
	arguments: z.string().refine(isJsonObject, {
		message: "JSON のオブジェクトとして不正です",
	}),
});

export type ScriptFormValues = z.infer<typeof ScriptFormSchema>;

/** フォームの値を CMS に保存する `data` の形に変換する */
export function toScriptData(values: ScriptFormValues) {
	return {
		title: values.title,
		description: values.description,
		template: values.template,
		arguments: JSON.parse(values.arguments) as Record<string, unknown>,
	};
}

interface ScriptFormProps {
	/** `<form>` の id (外のボタンから `form="..."` で送信するとき) */
	id?: string;
	disabled?: boolean;
	values?: ScriptFormValues;
	/** 送信ボタンを出さない (画面の見出しの横に置くとき) */
	hideSubmit?: boolean;
	submitLabel?: string;
	onSubmit: (values: ScriptFormValues) => void;
}

const codeClassName = "bg-muted font-mono text-[13px] leading-6";

export function ScriptForm(props: ScriptFormProps) {
	const {
		register,
		handleSubmit,
		formState: { errors },
	} = useForm<ScriptFormValues>({
		resolver: zodResolver(ScriptFormSchema),
		defaultValues:
			props.values ??
			({
				title: "",
				description: "",
				template: "",
				arguments: "{}",
			} satisfies ScriptFormValues),
	});

	return (
		<form
			id={props.id}
			onSubmit={handleSubmit(props.onSubmit)}
			className="grid gap-6"
		>
			<Field label="タイトル" error={errors.title?.message}>
				<Input
					{...register("title")}
					aria-invalid={errors.title ? true : undefined}
				/>
			</Field>

			<Field label="説明" error={errors.description?.message}>
				<Input
					{...register("description")}
					aria-invalid={errors.description ? true : undefined}
				/>
			</Field>

			<Field label="コード (Node.js)" error={errors.template?.message}>
				<Textarea
					{...register("template")}
					spellCheck={false}
					className={`${codeClassName} min-h-64`}
					aria-invalid={errors.template ? true : undefined}
				/>
			</Field>

			<Field
				label="引数 (JSON Schema)"
				hint="試し実行と番組の設定で、この形の入力欄が出ます"
				error={errors.arguments?.message}
			>
				<Textarea
					{...register("arguments")}
					spellCheck={false}
					placeholder='{"type":"object","properties":{}}'
					className={`${codeClassName} min-h-24`}
					aria-invalid={errors.arguments ? true : undefined}
				/>
			</Field>

			{!props.hideSubmit && (
				<div>
					<Button disabled={props.disabled} type="submit">
						{props.submitLabel ?? (props.values ? "保存" : "作る")}
					</Button>
				</div>
			)}
		</form>
	);
}
