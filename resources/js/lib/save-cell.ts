import { router } from '@inertiajs/vue3';

import type { CellChange } from '@/components/grid/columns';

/** Grava uma célula editada na grade com PATCH só do campo alterado (o backend trava o campo). */
export function saveCell(resource: string, change: CellChange) {
    router.patch(
        `/${resource}/${change.id}`,
        { [change.field]: change.newValue as string | number | boolean | null },
        {
            preserveScroll: true,
            preserveState: true,
        },
    );
}
