import { programsGroup, stationChart, webGroup } from './workload-benchmarks.js';
import { buildGroup, nativeUiGroup } from './build-ui-benchmarks.js';
import { interopGroup, parallelGroup } from './compute-interop-benchmarks.js';
import { packagesGroup } from './package-benchmarks.js';

export const benchmarkGroups = [
  programsGroup,
  buildGroup,
  webGroup,
  packagesGroup,
  { ...parallelGroup, charts: [...parallelGroup.charts, stationChart] },
  interopGroup,
  nativeUiGroup,
];
