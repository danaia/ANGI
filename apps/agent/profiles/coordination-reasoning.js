export default async function angiCoordinationReasoning() {
  return {
    'chat.params': async ({ agent, model }, { options }) => {
      if ((agent === 'angi-tester' || agent === 'angi-orchestrator') &&
          model.providerID === 'lmstudio' && model.id === 'qwen/qwen4-35b-a3b') {
        options.reasoningEffort = 'none'
      }
    },
  }
}
