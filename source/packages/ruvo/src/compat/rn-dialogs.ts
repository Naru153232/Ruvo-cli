// ruvo/rn-dialogs。React Native の Modal と Alert。
import { jsx } from "ruvo/jsx-runtime";
import type { VNode } from "ruvo/jsx-runtime";
import { Modal as RuvoModal } from "ruvo/overlay";
import { toStyle } from "ruvo/rn-style";

export { Alert, FeedbackHost } from "ruvo/feedback";

type Props = Record<string, any>;

export function Modal(props: Props): VNode {
	const { visible = true, animationType = "none", style, ...rest } = props;

	return jsx(RuvoModal, {
		...rest,
		visible,
		animationType,
		// React Native の Modal は、余白を持たない。
		style: toStyle([{ padding: 0 }, style]),
	} as any);
}
