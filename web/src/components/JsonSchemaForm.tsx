import Form from "@rjsf/core";
import type { IconButtonProps, RJSFSchema } from "@rjsf/utils";
import validator from "@rjsf/validator-ajv8";

interface JsonSchemaFormProps {
	schema: RJSFSchema;
	formData?: Record<string, unknown>;
	/** 送信ボタンを出さない (他のフォームの中に値の入力欄として置くとき) */
	hideSubmit?: boolean;
	onChange?: (values: Record<string, unknown>) => void;
	onSubmit?: (values: Record<string, unknown>) => void;
}

const buildUiSchema = (
	schema: Record<string, unknown>,
): Record<string, { "ui:widget": string }> => {
	const properties = schema.properties as Record<
		string,
		Record<string, unknown>
	>;
	if (typeof properties !== "object") {
		return {};
	}
	const uiSchemas: Record<string, { "ui:widget": string }> = {};
	for (const [k, v] of Object.entries(properties)) {
		if (v.uiType === "textarea") {
			uiSchemas[k] = { "ui:widget": "textarea" };
		}
	}
	return uiSchemas;
};

/**
 * @rjsf/core は bootstrap 3 風のクラスだけを付けた素の HTML を出すので、
 * ラッパーの下を Input・Textarea・Button (outline) と同じ見た目にそろえる
 */
const css = `
.json-schema-form fieldset { border: 0; margin: 0; padding: 0; min-width: 0; display: grid; gap: 1rem; }
.json-schema-form legend { display: none; }
.json-schema-form fieldset fieldset legend { display: block; font-size: 0.875rem; font-weight: 500; margin-bottom: 0.5rem; padding: 0; }
.json-schema-form .form-group { display: grid; gap: 0.375rem; margin: 0; }
.json-schema-form .control-label, .json-schema-form label { font-size: 0.875rem; font-weight: 500; }
.json-schema-form .required { color: hsl(var(--muted-foreground)); margin-left: 0.125rem; }
.json-schema-form input:not([type="checkbox"]):not([type="radio"]), .json-schema-form select, .json-schema-form textarea {
	width: 100%; border-radius: calc(var(--radius, 0.5rem) - 2px); border: 1px solid hsl(var(--input));
	background: hsl(var(--background)); color: inherit; padding: 0 0.75rem; font-size: 0.875rem; font-family: inherit;
}
.json-schema-form input:not([type="checkbox"]):not([type="radio"]), .json-schema-form select { height: 2.25rem; }
.json-schema-form textarea { min-height: 5rem; padding-top: 0.5rem; padding-bottom: 0.5rem; }
.json-schema-form input::placeholder, .json-schema-form textarea::placeholder { color: hsl(var(--muted-foreground)); }
.json-schema-form .checkbox label, .json-schema-form .radio label { display: inline-flex; align-items: center; gap: 0.5rem; font-weight: 400; }
.json-schema-form .field-description { margin: 0; font-size: 0.75rem; color: hsl(var(--muted-foreground)); }
.json-schema-form .help-block { margin: 0; font-size: 0.75rem; color: hsl(var(--muted-foreground)); }
.json-schema-form .error-detail, .json-schema-form .errors { margin: 0; padding: 0; list-style: none; font-size: 0.75rem; color: hsl(var(--destructive)); }
.json-schema-form .errors .panel-heading, .json-schema-form .errors h3 { display: none; }
.json-schema-form .errors ul { margin: 0; padding: 0; list-style: none; }
.json-schema-form .has-error input, .json-schema-form .has-error textarea, .json-schema-form .has-error select { border-color: hsl(var(--destructive)); }
.json-schema-form button, .json-schema-form .btn {
	display: inline-flex; align-items: center; justify-content: center; height: 2.25rem; padding: 0 1rem;
	border-radius: calc(var(--radius, 0.5rem) - 2px); border: 1px solid hsl(var(--input)); background: transparent;
	color: inherit; font-size: 0.875rem; font-weight: 500; cursor: pointer;
}
.json-schema-form button:hover, .json-schema-form .btn:hover { background: hsl(var(--muted)); }
.json-schema-form button:disabled { opacity: 0.55; pointer-events: none; }
.json-schema-form .array-item { display: flex; align-items: flex-end; gap: 0.5rem; }
.json-schema-form .array-item > :first-child { flex: 1; min-width: 0; }
.json-schema-form .array-item-toolbox .btn-group { display: flex !important; gap: 0.25rem; }
.json-schema-form .array-item-toolbox button, .json-schema-form .array-item-add button {
	flex: none !important; width: auto; padding: 0 0.75rem !important; font-weight: 500 !important;
}
.json-schema-form .field-array > button { justify-self: start; }
.json-schema-form form > div:last-child:has(> button[type="submit"]) { margin-top: 1rem; }
`;

/** @rjsf/core の既定のボタンは bootstrap のアイコンフォント頼みで空になるので、文字のボタンにする */
const textButton =
	(label: string) =>
	({
		icon,
		iconType,
		uiSchema,
		registry,
		className,
		...props
	}: IconButtonProps) => (
		<button type="button" {...props} title={label}>
			{label}
		</button>
	);

const buttonTemplates = {
	AddButton: textButton("追加"),
	RemoveButton: textButton("削除"),
	MoveUpButton: textButton("上へ"),
	MoveDownButton: textButton("下へ"),
	CopyButton: textButton("複製"),
};

export function JsonSchemaForm(props: JsonSchemaFormProps) {
	const uiSchema = buildUiSchema(props.schema);
	return (
		<div className="json-schema-form">
			<style>{css}</style>
			<Form
				schema={props.schema}
				uiSchema={uiSchema}
				validator={validator}
				templates={{ ButtonTemplates: buttonTemplates }}
				formData={props.formData}
				tagName={props.hideSubmit ? "div" : undefined}
				onChange={(e) =>
					props.onChange?.(e.formData as Record<string, unknown>)
				}
				onSubmit={(e) =>
					props.onSubmit?.(e.formData as Record<string, unknown>)
				}
			>
				{props.hideSubmit ? <></> : undefined}
			</Form>
		</div>
	);
}
