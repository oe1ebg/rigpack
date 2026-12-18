<script lang="ts">
  interface Props {
    label: string;
    onswitch: () => void;
    disabled?: boolean;
  }
  let { label, onswitch, disabled = false }: Props = $props();
</script>

<button type="button" class="rp-shell-switch" onclick={onswitch} {disabled}>{label}</button>
