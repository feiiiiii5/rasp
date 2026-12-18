import { used, Color, type Shape } from './util';
import * as ns from './ns';
import type { T } from './types';
import missing from './nope';
import chalk from 'chalk';
import _ from 'lodash';
import { helper } from './barrel';
import Default from './default-export';

export const a: T = used(Color.Red, ns.one, chalk, _, helper, Default);
export type { Shape };
