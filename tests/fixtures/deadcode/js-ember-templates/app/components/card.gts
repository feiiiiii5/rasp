import Component from 'tone-kit';
import { wide } from '../lib/wide';
import type { Shape } from 'shape-kit';

const Title: Shape = <template><h1>{{yield}}</h1></template>;

export default class Card extends Component {
  size = wide;

  <template>
    <Title>{{this.size}} it's</Title>
  </template>

  get double() {
    return this.size * 2;
  }
}
