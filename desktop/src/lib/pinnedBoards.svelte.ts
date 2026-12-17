import { z } from "zod";

import useLocalStorage from "@app/lib/useLocalStorage.svelte";

const schema = z.array(
  z.object({
    rid: z.string(),
    board: z.string(),
    name: z.string(),
    repoName: z.string(),
  }),
);

export type PinnedBoard = z.infer<typeof schema>[number];

const stored = useLocalStorage(
  "pinnedBoards",
  schema,
  [],
  !window.localStorage,
);

export const pinnedBoards = {
  get list(): PinnedBoard[] {
    return stored.value;
  },

  has(rid: string, board: string): boolean {
    return stored.value.some(p => p.rid === rid && p.board === board);
  },

  toggle(pin: PinnedBoard) {
    stored.update(list =>
      list.some(p => p.rid === pin.rid && p.board === pin.board)
        ? list.filter(p => !(p.rid === pin.rid && p.board === pin.board))
        : [...list, pin],
    );
  },

  unpin(rid: string, board: string) {
    stored.update(list =>
      list.filter(p => !(p.rid === rid && p.board === board)),
    );
  },

  rename(rid: string, board: string, name: string) {
    if (
      !stored.value.some(
        p => p.rid === rid && p.board === board && p.name !== name,
      )
    ) {
      return;
    }
    stored.update(list =>
      list.map(p => (p.rid === rid && p.board === board ? { ...p, name } : p)),
    );
  },
};
