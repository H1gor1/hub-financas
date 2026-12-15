export const cardKinds = {
    food: 'Alimentação',
    meal: 'Refeição',
    multi_benefit: 'Multibenefício',
};

export const categories = {
    grocery: 'Mercado',
    restaurant: 'Restaurante',
    bakery: 'Padaria',
    delivery: 'Delivery',
    other: 'Outros',
};

export const entryKinds = {
    expense: 'Gasto',
    recharge: 'Recarga',
    refund: 'Estorno',
    adjustment: 'Ajuste de saldo',
};

export interface MealCard {
    id: number;
    name: string;
    issuer: string;
    kind: keyof typeof cardKinds;
    expected_amount: string;
    recharge_day: number;
    active: boolean;
}

export interface Entry {
    id: number;
    kind: keyof typeof entryKinds;
    on_date: string;
    delta: string;
    merchant: string | null;
    category: keyof typeof categories | null;
    notes: string | null;
    refunded: boolean;
}
