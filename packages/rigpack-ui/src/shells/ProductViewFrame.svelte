<script lang="ts">
  // Renders the component of a product view with the props that the kit promises: the session, the API object and the platform.
  import type { Component } from 'svelte';
  import type { Platform, RigpackApi } from '../logic/platform.js';
  import type { Session } from '../logic/session.js';
  import type { ProductView, ProductViewProps } from '../state/navigation.js';

  interface Props {
    view: ProductView;
    session: Session;
    api: RigpackApi;
    platform: Platform;
  }
  let { view, session, api, platform }: Props = $props();
  const View = $derived(view.component as unknown as Component<ProductViewProps>);
</script>

<section class="product-view" aria-label={view.label} data-rp-product-view={view.id}>
  <View {session} {api} {platform} />
</section>
