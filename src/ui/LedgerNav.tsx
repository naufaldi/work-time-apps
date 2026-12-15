import { createRovingFocus, definePrimitive } from "@ui-sdk/core";
import { createParts } from "@ui-sdk/react/primitive";

interface LedgerNavOptions {
  onOpen?: (key: string) => void;
}

/** The Today ledger's to-do titles as one Tab stop: Up/Down, Home/End move, Enter opens. */
const ledgerNav = definePrimitive({
  name: "ledger-nav",
  options: { onOpen: "callback" },
  state: (_options: LedgerNavOptions) => ({ focused: null as string | null }),
  api: (context) => {
    const roving = createRovingFocus(context, { slot: "item", key: "focused" });
    return {
      roving,
      open: (key: string) => context.options().onOpen?.(key),
    };
  },
  slots: (slot) => ({
    item: slot<{ value: string }>({
      role: "button",
      focus: "roving",
      props: { value: "string" },
      attrs: (state, part) => ({
        type: "button",
        tabindex: part.api.roving.tabIndex(state, part),
      }),
      press: ({ api, key }) => api.open(key),
      on: {
        keydown: (event, { el, api }) => {
          if (el) api.roving.keydown(event, el);
        },
      },
      bind: (el, part) => part.api.roving.bind(el, part),
    }),
  }),
});

const parts = createParts(ledgerNav, { item: "button" });

export const LedgerNav = parts.Root;
export const LedgerItem = parts.Item;
