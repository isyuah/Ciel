import { defineConfig } from 'astro/config';

export default defineConfig({
  site: 'https://ciel.isyuah.top',
  devToolbar: { enabled: false },
  build: { inlineStylesheets: 'always' },
});
