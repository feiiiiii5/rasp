import { Button } from '@mono/ui';
import { Card } from '../components/card';
import { format } from '@mono/utils';

export default function Page() {
  return <Card title={format('x')}><Button /></Card>;
}
