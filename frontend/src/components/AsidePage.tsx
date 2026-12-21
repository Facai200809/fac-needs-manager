import { Card } from '@/components/ui/card'
import type { HTMLAttributes, ReactNode } from 'react'


export interface AsidePageProps extends HTMLAttributes<HTMLDivElement> {
    aside: ReactNode
}



const AsidePage = (props: AsidePageProps) => {
    return (
        <>
            {/*  aside 卡片（shadow/圆角与对话页 SplitShell 卡片对齐） */}
            <Card className="w-96 shrink-0 overflow-hidden border-0 shadow-xs/5">
                {props.aside}
            </Card>
            {/* body 卡片 */}
            <Card className="min-w-0 flex-1 overflow-hidden border-0 shadow-xs/5">
                {props.children}
            </Card>
        </>

    )
}


export default AsidePage