import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

export function GET() {
  const notices = [
    ['Ciel', '../LICENSE'],
    ['Geist', 'node_modules/@fontsource-variable/geist/LICENSE'],
    ['Lucide', 'node_modules/@lucide/astro/LICENSE'],
  ];
  const text = notices.map(([name, path]) => name + '\n\n' + readFileSync(resolve(path), 'utf8'));
  text.push(`Daytrip / 短片现场录音

以下录音由作者发布至公有领域，来源为 Wikimedia Commons。短片使用经剪辑、均衡与混音的片段。

安大略湖岸浪声   Dsw4
https://commons.wikimedia.org/wiki/File:Waves.ogg

列车行驶声   stephan
https://commons.wikimedia.org/wiki/File:Complete_train_ride_4_minutes.ogg

键盘打字声   teto_yasha
https://commons.wikimedia.org/wiki/File:Typing_medium_speed.ogg`);
  return new Response(text.join('\n\n'), { headers: { 'Content-Type': 'text/plain; charset=utf-8' } });
}
