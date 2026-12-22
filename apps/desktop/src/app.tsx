import { TooltipProvider } from "@/components/ui/tooltip";
import { VolumesView } from "@/features/volumes/volumes-view";

export function App() {
  return (
    <TooltipProvider>
      <VolumesView />
    </TooltipProvider>
  );
}
