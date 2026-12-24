import { helper } from './helper';
const pages = import.meta.glob(['./pages/*.ts', '!./pages/draft.ts']);
export const start = [helper, pages];
