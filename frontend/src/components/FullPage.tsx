import { Card } from '@/components/ui/card'
import type { HTMLAttributes } from 'react'



const FullPage = (props: HTMLAttributes<HTMLDivElement>) => {
    return (
        <Card className="min-w-0 flex-1 overflow-hidden border-0 shadow-xs/5">
            {props.children}
        </Card>
    )
}

export default FullPage

