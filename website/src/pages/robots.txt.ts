import type { APIRoute } from 'astro';

export const GET: APIRoute = ({ site }) => {
  const sitemap = new URL('/sitemap.xml', site);
  const rules = ['User-agent: *', 'Allow: /', '', 'Sitemap: ' + sitemap.href, ''];
  return new Response(rules.join('\n'), {
    headers: { 'Content-Type': 'text/plain; charset=utf-8' },
  });
};
